#![no_std]

//! A pure Rust, `#![no_std]` implementation of a perfect hash function.
//!
//! This library provides zero heap allocation, zero external dependencies,
//! and is suitable for embedded systems, OS kernels, or any `no_std` environment.
//!
//! # Overview
//!
//! Perfect hashing guarantees O(1) lookup time with no collisions for a known,
//! static set of keys. This implementation uses a simplified CHD (Czech, Havas, Dietz)
//! algorithm with FNV-1a hashing.
//!
//! # Important
//!
//! For the algorithm to succeed, the table size should be larger than the number of keys.
//! A common rule is to use `M = ceil(N * 1.23)` where N is the number of keys.
//! This provides enough "slack" to find collision-free placements.
//!
//! # Example
//!
//! ```
//! use perfect_hash::{build_perfect_hash, get_perfect_index};
//!
//! const N: usize = 8; // number of keys
//! const M: usize = 10; // table size (larger than N)
//! let keywords: [&[u8]; N] = [
//!     b"if", b"else", b"while", b"for",
//!     b"return", b"class", b"def", b"import"
//! ];
//!
//! // Build the displacement array (G)
//! let g: [u32; M] = build_perfect_hash::<N, M>(keywords);
//!
//! // Build a mapping from perfect index to original index
//! let mut mapping = [usize::MAX; M];
//! for (i, &kw) in keywords.iter().enumerate() {
//!     let idx = get_perfect_index::<M>(kw, &g);
//!     mapping[idx] = i;
//! }
//!
//! // Perform O(1) lookup
//! let query = b"return";
//! let idx = get_perfect_index::<M>(query, &g);
//!
//! // Verify the lookup (required for unknown inputs)
//! let orig_idx = mapping[idx];
//! assert_eq!(keywords[orig_idx], query);
//! ```

/// FNV-1a hash function.
///
/// Fast, deterministic, and requires zero standard library support.
/// Uses the 32-bit FNV prime and offset basis.
///
/// # Arguments
///
/// * `bytes` - The byte slice to hash
/// * `seed` - The displacement seed (use `0x811c9dc5` for initial bucket hashing)
///
/// # Returns
///
/// A 32-bit hash value
#[inline]
pub const fn fnv1a(bytes: &[u8], seed: u32) -> u32 {
    let mut h = seed;
    let mut i = 0;
    while i < bytes.len() {
        h ^= bytes[i] as u32;
        h = h.wrapping_mul(0x01000193);
        i += 1;
    }
    h
}

/// A bucket structure for grouping keys during perfect hash construction.
///
/// Uses fixed-size arrays to avoid heap allocation.
#[derive(Copy, Clone)]
struct Bucket<'a, const N: usize> {
    original_index: usize,
    keys: [Option<&'a [u8]>; N],
    len: usize,
}

/// Builds a perfect hash lookup table (G array).
///
/// This function constructs a displacement array that guarantees collision-free
/// hashing for the given set of keys. Each key will map to a unique index
/// in the range `[0, M)`.
///
/// # Algorithm
///
/// 1. Hash keys into buckets using FNV-1a with a fixed seed
/// 2. Sort buckets by size (descending) to process larger buckets first
/// 3. For each bucket, find a displacement seed that places all keys
///    into unoccupied slots without internal collisions
///
/// # Type Parameters
///
/// * `N` - The number of keys
/// * `M` - The size of the hash table (should be >= N, recommended M = ceil(N * 1.23))
///
/// # Arguments
///
/// * `keys` - A fixed-size array of byte slices representing the keys
///
/// # Returns
///
/// An array of displacement seeds (G array) of size M for O(1) lookups
///
/// # Note
///
/// If no valid displacement can be found within the iteration limit,
/// the corresponding bucket will have seed 0. Consider increasing M
/// or using different keys if this happens frequently.
pub fn build_perfect_hash<const N: usize, const M: usize>(keys: [&[u8]; N]) -> [u32; M] {
    // Initialize our buckets (indexed by first hash)
    let mut buckets = [Bucket {
        original_index: 0,
        keys: [None; N],
        len: 0,
    }; M];

    // Assign original indices so we know where to save the seed later
    let mut i = 0;
    while i < M {
        buckets[i].original_index = i;
        i += 1;
    }

    // Step 1: Hash keys into buckets
    for key in keys {
        let h1 = (fnv1a(key, 0x811c9dc5) as usize) % M;
        let b = &mut buckets[h1];
        b.keys[b.len] = Some(key);
        b.len += 1;
    }

    // Step 2: Sort buckets by size (descending).
    // Using selection sort to avoid core::slice dependencies.
    for i in 0..M {
        let mut max_idx = i;
        for j in (i + 1)..M {
            if buckets[j].len > buckets[max_idx].len {
                max_idx = j;
            }
        }
        // Swap
        buckets.swap(i, max_idx);
    }

    let mut g = [0u32; M];
    let mut occupied = [false; M];

    // Step 3: Find the displacement seed for each bucket
    for bucket in &buckets {
        if bucket.len == 0 {
            continue; // Empty buckets don't need a displacement seed
        }

        let mut d = 1u32; // Start trying seeds at 1

        // Limit iterations to prevent infinite loops
        // In practice, a valid seed is usually found quickly
        while d < 10000 {
            let mut success = true;
            let mut slots = [0usize; M];
            let mut slots_len = 0;

            for i in 0..bucket.len {
                // Unwrap is safe here because we only iterate up to `bucket.len`
                let key = bucket.keys[i].unwrap();
                let slot = (fnv1a(key, d) as usize) % M;

                // Rule 1: Is this slot globally occupied by a previous bucket?
                if occupied[slot] {
                    success = false;
                    break;
                }

                // Rule 2: Did two items in THIS bucket hit the same slot?
                let mut local_collision = false;
                for &slot_check in slots.iter().take(slots_len) {
                    if slot_check == slot {
                        local_collision = true;
                        break;
                    }
                }

                if local_collision {
                    success = false;
                    break;
                }

                slots[slots_len] = slot;
                slots_len += 1;
            }

            if success {
                // We found a collision-free seed!
                g[bucket.original_index] = d;
                for i in 0..slots_len {
                    occupied[slots[i]] = true;
                }
                break;
            }

            d += 1; // Seed failed, try the next one
        }
    }

    g // Return our perfect hash blueprint
}

/// Computes the perfect hash index for a given key.
///
/// This is the O(1) lookup function. It uses the precomputed G array
/// to determine the exact index where the key should be stored.
///
/// # Arguments
///
/// * `key` - The byte slice to look up
/// * `g` - The displacement array from [`build_perfect_hash`]
///
/// # Returns
///
/// An index in the range `[0, M)`. For keys that were in the original set,
/// this index is unique and can be used to index into a parallel data array.
///
/// # Safety
///
/// For keys that were in the original set, the returned index is guaranteed
/// to be unique (no two keys from the set will map to the same index).
/// For unknown keys, the index will still be in bounds `[0, M)` but you
/// should verify the key explicitly if needed.
///
/// # Usage Pattern
///
/// ```
/// use perfect_hash::{build_perfect_hash, get_perfect_index};
///
/// // Build phase
/// const N: usize = 8;
/// const M: usize = 10;
/// let keys: [&[u8]; N] = [b"a", b"b", b"c", b"d", b"e", b"f", b"g", b"h"];
/// let g = build_perfect_hash::<N, M>(keys);
///
/// // Build parallel data array
/// let mut data = [0u32; M];
/// for (i, &key) in keys.iter().enumerate() {
///     let idx = get_perfect_index::<M>(key, &g);
///     data[idx] = i as u32; // Store the original index
/// }
///
/// // Lookup phase
/// let query = b"c";
/// let idx = get_perfect_index::<M>(query, &g);
/// let original_index = data[idx];
/// // Verify if needed: if keys[original_index] == query { ... }
/// ```
#[inline]
pub const fn get_perfect_index<const M: usize>(key: &[u8], g: &[u32; M]) -> usize {
    // 1. Find the bucket
    let h1 = (fnv1a(key, 0x811c9dc5) as usize) % M;

    // 2. Grab the displacement seed from our table
    let d = g[h1];

    // 3. Hash one final time with the seed to find the exact index
    (fnv1a(key, d) as usize) % M
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_keywords() {
        const N: usize = 8;
        const M: usize = 10; // M > N for algorithm to work
        let keywords: [&[u8]; N] = [
            b"if", b"else", b"while", b"for", b"return", b"class", b"def", b"import",
        ];

        let g: [u32; M] = build_perfect_hash::<N, M>(keywords);

        // Build a mapping from perfect index to original index
        let mut mapping = [usize::MAX; M];
        for (i, &kw) in keywords.iter().enumerate() {
            let idx = get_perfect_index::<M>(kw, &g);
            mapping[idx] = i;
        }

        // Verify each key maps to a unique index and we can recover it
        for &kw in &keywords {
            let idx = get_perfect_index::<M>(kw, &g);
            let orig_idx = mapping[idx];
            assert_ne!(
                orig_idx,
                usize::MAX,
                "Key {:?} mapped to uninitialized slot",
                kw
            );
            assert_eq!(keywords[orig_idx], kw);
        }

        // Verify all indices are unique (no collisions)
        let mut seen = [false; M];
        for &kw in &keywords {
            let idx = get_perfect_index::<M>(kw, &g);
            assert!(!seen[idx], "Collision at index {} for key {:?}", idx, kw);
            seen[idx] = true;
        }
    }

    #[test]
    fn test_fnv1a() {
        // Test FNV-1a produces consistent results
        let hash1 = fnv1a(b"test", 0x811c9dc5);
        let hash2 = fnv1a(b"test", 0x811c9dc5);
        assert_eq!(hash1, hash2);

        // Different inputs produce different hashes
        let hash3 = fnv1a(b"test2", 0x811c9dc5);
        assert_ne!(hash1, hash3);
    }

    #[test]
    fn test_larger_set() {
        const N: usize = 16;
        const M: usize = 20; // M > N
        let keywords: [&[u8]; N] = [
            b"if", b"else", b"while", b"for", b"return", b"class", b"def", b"import", b"from",
            b"as", b"with", b"try", b"except", b"finally", b"raise", b"assert",
        ];

        let g: [u32; M] = build_perfect_hash::<N, M>(keywords);

        // Build a mapping from perfect index to original index
        let mut mapping = [usize::MAX; M];
        for (i, &kw) in keywords.iter().enumerate() {
            let idx = get_perfect_index::<M>(kw, &g);
            mapping[idx] = i;
        }

        // Verify each key maps to a unique index
        let mut used = [false; M];
        for &kw in &keywords {
            let index = get_perfect_index::<M>(kw, &g);
            assert!(
                !used[index],
                "Collision at index {} for key {:?}",
                index, kw
            );
            used[index] = true;

            // Verify we can recover the original key
            let orig_idx = mapping[index];
            assert_eq!(keywords[orig_idx], kw);
        }
    }

    #[test]
    fn test_get_perfect_index_const() {
        // get_perfect_index is const fn, so it can be evaluated at compile time
        // when given const inputs
        const N: usize = 4;
        static G: [u32; N] = [1, 1, 1, 1]; // Dummy G array for const test

        // This demonstrates the function can be used in const contexts
        const _INDEX: usize = get_perfect_index::<N>(b"c", &G);
        const { assert!(_INDEX < N) };
    }

    #[test]
    fn test_data_association() {
        // Test the common pattern of associating data with keys
        const N: usize = 5;
        const M: usize = 7;
        let keys: [&[u8]; N] = [b"red", b"green", b"blue", b"yellow", b"purple"];
        let values: [u32; N] = [0xFF0000, 0x00FF00, 0x0000FF, 0xFFFF00, 0xFF00FF];

        let g: [u32; M] = build_perfect_hash::<N, M>(keys);

        // Build parallel data array
        let mut data = [0u32; M];
        for (i, &key) in keys.iter().enumerate() {
            let idx = get_perfect_index::<M>(key, &g);
            data[idx] = values[i];
        }

        // Verify lookups return correct data
        for (i, &key) in keys.iter().enumerate() {
            let idx = get_perfect_index::<M>(key, &g);
            assert_eq!(data[idx], values[i]);
        }
    }
}
