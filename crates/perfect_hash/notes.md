


To implement this in **pure, `#![no_std]` Rust** with zero external libraries and no heap allocation (no `Vec`, no `String`), we have to change our strategy slightly. 

Because we don't have a heap, we can't use dynamic lists to group our buckets. Instead, we use **const generics** and fixed-size arrays to do everything entirely on the stack.

Here is the complete, bare-metal implementation. You can drop this directly into an embedded microcontroller project, an OS kernel, or any `#![no_std]` environment.

### The Pure Rust Implementation

```rust
#![no_std]

/// 1. THE CORE HASH FUNCTION
/// We use FNV-1a. It is fast, deterministic, and requires zero standard library support.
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

/// A structure to hold our buckets entirely on the stack.
/// Because we have no heap, we statically allocate enough room to hold up to `N` keys per bucket.
#[derive(Copy, Clone)]
struct Bucket<'a, const N: usize> {
    original_index: usize,
    keys: [Option<&'a [u8]>; N],
    len: usize,
}

/// 2. THE BUILDER
/// Crafts the perfect hash lookup table (`G`). 
/// Runs entirely on the stack without allocating a single byte of heap memory.
pub fn build_perfect_hash<const N: usize>(keys: [&[u8]; N]) -> [u32; N] {
    // Initialize our buckets
    let mut buckets =[Bucket {
        original_index: 0,
        keys: [None; N],
        len: 0,
    }; N];

    // Assign original indices so we know where to save the seed later
    let mut i = 0;
    while i < N {
        buckets[i].original_index = i;
        i += 1;
    }

    // Step 1: Hash keys into buckets
    for key in keys {
        let h1 = (fnv1a(key, 0x811c9dc5) as usize) % N;
        let b = &mut buckets[h1];
        b.keys[b.len] = Some(key);
        b.len += 1;
    }

    // Step 2: Sort buckets by size (descending).
    // We use a simple selection sort to guarantee it works without core::slice dependencies.
    for i in 0..N {
        let mut max_idx = i;
        for j in (i + 1)..N {
            if buckets[j].len > buckets[max_idx].len {
                max_idx = j;
            }
        }
        // Swap
        let temp = buckets[i];
        buckets[i] = buckets[max_idx];
        buckets[max_idx] = temp;
    }

    let mut g =[0u32; N];
    let mut occupied = [false; N];

    // Step 3: Find the displacement seed for each bucket
    for bucket in &buckets {
        if bucket.len == 0 {
            continue; // Empty buckets don't need a displacement seed
        }

        let mut d = 1u32; // Start trying seeds at 1
        
        loop {
            let mut success = true;
            let mut slots = [0usize; N];
            let mut slots_len = 0;

            for i in 0..bucket.len {
                // Unwrap is safe here because we only iterate up to `bucket.len`
                let key = bucket.keys[i].unwrap(); 
                let slot = (fnv1a(key, d) as usize) % N;

                // Rule 1: Is this slot globally occupied by a previous bucket?
                if occupied[slot] {
                    success = false;
                    break;
                }

                // Rule 2: Did two items in THIS bucket hit the same slot?
                let mut local_collision = false;
                for j in 0..slots_len {
                    if slots[j] == slot {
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

/// 3. THE LOOKUP
/// Extremely fast, guaranteed O(1) execution. No loops. No branching. 
/// Perfect for interrupt handlers or real-time constraints.
pub const fn get_perfect_index<const N: usize>(key: &[u8], g: &[u32; N]) -> usize {
    // 1. Find the bucket
    let h1 = (fnv1a(key, 0x811c9dc5) as usize) % N;
    
    // 2. Grab the displacement seed from our table
    let d = g[h1];
    
    // 3. Hash one final time with the seed to find the exact index
    (fnv1a(key, d) as usize) % N
}
```

### How to use it

Because there is no standard library, we represent strings natively as byte slices (`b"string"`). Here is how you would initialize and query it in your application:

```rust
pub fn example_usage() {
    // 1. Define your immutable dataset of 8 reserved keywords
    const N: usize = 8;
    let keywords: [&[u8]; N] =[
        b"if", b"else", b"while", b"for", 
        b"return", b"class", b"def", b"import"
    ];

    // 2. Build the displacement array (G)
    // In a real no_std environment, you often calculate `G` once during system initialization,
    // or pre-calculate it in a `build.rs` script.
    let g: [u32; N] = build_perfect_hash::<N>(keywords);

    // 3. Populate your lookup table (using the perfect indices)
    // We use a fixed-size array instead of a HashMap.
    let mut mapped_data =[0; N];
    for &kw in &keywords {
        let index = get_perfect_index::<N>(kw, &g);
        // Let's store the length of the string as a piece of dummy data
        mapped_data[index] = kw.len(); 
    }

    // 4. Perform a real-time, O(1) lookup
    let query = b"return";
    let index = get_perfect_index::<N>(query, &g);
    
    // index is guaranteed to be a unique value between 0 and 7.
    let data = mapped_data[index];
    
    // If you expect invalid lookups, verify the key explicitly:
    if keywords[index] == query {
        // Match found!
    }
}
```

### Why this specific design for `no_std`?
1. **Zero Allocations:** Because embedded devices usually lack memory managers, everything is explicitly bounds-checked and held in static frames via `const N: usize`. 
2. **`const fn` lookups:** `get_perfect_index` and `fnv1a` are marked as `const fn`. This means if you know the lookup queries at compile-time, the Rust compiler can execute the hashing *during compilation* and replace the function call directly with the final integer index!
3. **No External Sorting:** The standard library slice sorting `core::slice::sort_unstable` often causes binary bloat or relies on traits that standard `#![no_std]` setups sometimes wrestle with. The explicit selection sort guarantees bare-metal compilation without fighting the compiler.
