//! Perfect Hash vs HashMap - Performance comparison

use criterion::{criterion_group, criterion_main, Criterion, Throughput, BatchSize};
use poe_tree::quick_tree;
use std::hint::black_box;

/// Benchmark 1: HashMap lookup (current implementation)
fn hashmap_lookup(c: &mut Criterion) {
    let tree = quick_tree();
    let node_ids: Vec<u16> = tree.iter_nodes().map(|(id, _)| id).collect();
    let queries: Vec<u16> = node_ids.iter().take(100).copied().collect();

    let mut group = c.benchmark_group("lookup");
    group.throughput(Throughput::Elements(queries.len() as u64));

    group.bench_function("HashMap", |b| {
        b.iter_batched(
            || tree.iter_nodes().map(|(id, node)| (id, node.name.clone())).collect::<std::collections::HashMap<_,_>>(),
            |ref map| {
                for &qid in &queries {
                    black_box(map.get(&qid));
                }
            },
            BatchSize::SmallInput,
        );
    });
}

/// Benchmark 2: Perfect Hash lookup
fn perfect_hash_lookup(c: &mut Criterion) {
    let tree = quick_tree();
    let node_ids: Vec<u16> = tree.iter_nodes().map(|(id, _)| id).collect();
    let n = node_ids.len();
    let m = ((n as f64 * 1.23).ceil() as usize).max(n + 1);

    // Build perfect hash (one-time cost)
    let node_bytes: Vec<[u8; 2]> = node_ids.iter().map(|&id| id.to_le_bytes()).collect();
    let node_refs: Vec<&[u8]> = node_bytes.iter().map(|b| b.as_slice()).collect();
    let mut keys_array = vec![b"".as_slice(); n];
    for (i, key_ref) in node_refs.iter().enumerate() {
        keys_array[i] = key_ref;
    }
    let g = build_perfect_hash(&keys_array, m);

    // Build lookup table
    let mut table = vec![0u16; m];
    let mut valid = vec![false; m];
    for &node_id in &node_ids {
        let key = node_id.to_le_bytes();
        let idx = get_perfect_index(&key, &g, m);
        table[idx] = node_id;
        valid[idx] = true;
    }

    let queries: Vec<u16> = node_ids.iter().take(100).copied().collect();

    let mut group = c.benchmark_group("lookup");
    group.throughput(Throughput::Elements(queries.len() as u64));

    group.bench_function("PerfectHash", |b| {
        b.iter_batched(
            || (table.clone(), valid.clone()),
            |(ref tbl, ref vld)| {
                for &qid in &queries {
                    let key = qid.to_le_bytes();
                    let idx = get_perfect_index(&key, &g, m);
                    if vld[idx] && tbl[idx] == qid {
                        black_box(tbl[idx]);
                    }
                }
            },
            BatchSize::SmallInput,
        );
    });
}

/// Benchmark 3: HashMap iteration (fuzzy search)
fn hashmap_iteration(c: &mut Criterion) {
    let tree = quick_tree();

    c.bench_function("fuzzy_search_hashmap", |b| {
        b.iter(|| {
            let mut count = 0;
            for (_id, node) in tree.iter_nodes() {
                if node.name.contains("melee") {
                    count += 1;
                }
            }
            black_box(count);
        });
    });
}

/// Benchmark 4: Perfect Hash iteration (fuzzy search)
fn perfect_hash_iteration(c: &mut Criterion) {
    let tree = quick_tree();
    let node_ids: Vec<u16> = tree.iter_nodes().map(|(id, _)| id).collect();
    let n = node_ids.len();

    // Build parallel name array
    let names: Vec<String> = node_ids.iter()
        .filter_map(|&id| tree.get_node(id).map(|n| n.name.to_string()))
        .collect();

    c.bench_function("fuzzy_search_perfect_hash", |b| {
        b.iter(|| {
            let mut count = 0;
            for (i, name) in names.iter().enumerate() {
                if name.contains("melee") {
                    count += 1;
                    black_box(node_ids[i]);
                }
            }
            black_box(count);
        });
    });
}

// ============ Perfect Hash Implementation ============

fn build_perfect_hash(keys: &[&[u8]], m: usize) -> Vec<u32> {
    fn fnv1a(bytes: &[u8], seed: u32) -> u32 {
        let mut h = seed;
        for &b in bytes {
            h ^= b as u32;
            h = h.wrapping_mul(0x01000193);
        }
        h
    }
    
    let mut buckets: Vec<Vec<usize>> = vec![Vec::new(); m];
    for (i, key) in keys.iter().enumerate() {
        let h1 = fnv1a(key, 0x811c9dc5) as usize % m;
        buckets[h1].push(i);
    }
    buckets.sort_by(|a, b| b.len().cmp(&a.len()));
    
    let mut g = vec![0u32; m];
    let mut occupied = vec![false; m];
    
    for bucket in &buckets {
        if bucket.is_empty() { continue; }
        let mut d = 1u32;
        while d < 10000 {
            let mut success = true;
            let mut slots = Vec::new();
            for &key_idx in bucket {
                let slot = fnv1a(keys[key_idx], d) as usize % m;
                if occupied[slot] || slots.contains(&slot) {
                    success = false;
                    break;
                }
                slots.push(slot);
            }
            if success {
                let h1 = fnv1a(keys[bucket[0]], 0x811c9dc5) as usize % m;
                g[h1] = d;
                for slot in slots { occupied[slot] = true; }
                break;
            }
            d += 1;
        }
    }
    g
}

#[inline]
fn get_perfect_index(key: &[u8], g: &[u32], m: usize) -> usize {
    fn fnv1a(bytes: &[u8], seed: u32) -> u32 {
        let mut h = seed;
        for &b in bytes {
            h ^= b as u32;
            h = h.wrapping_mul(0x01000193);
        }
        h
    }
    let h1 = fnv1a(key, 0x811c9dc5) as usize % m;
    let d = g[h1];
    fnv1a(key, d) as usize % m
}

criterion_group!(
    benches,
    hashmap_lookup,
    perfect_hash_lookup,
    hashmap_iteration,
    perfect_hash_iteration,
);
criterion_main!(benches);
