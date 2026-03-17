use criterion::{criterion_group, criterion_main, Criterion};
use poe_tree::{quick_tree, type_wrappings::NodeId};
use blest_bfs_rs::{BFS, BFSConfig, BVSS, CSCMatrix};
use tokio::runtime::Runtime;
use std::hint::black_box;

const DESTINATION: NodeId = 62439; // enraged reaver
const STARTING_LOC: NodeId = 4739; // lhs side starting sorc node
const EXPECTED_LENGTH: usize = 31;

fn bench_bfs(c: &mut Criterion) {
    let tree = quick_tree();
    c.bench_function("BFS shortest path", |b| {
        b.iter(|| {
            let path = tree.bfs(STARTING_LOC, DESTINATION);
            assert_eq!(path.len(), EXPECTED_LENGTH);
            assert!(path.contains(&DESTINATION) && path.contains(&STARTING_LOC));
            black_box(&path);
        });
    });
}

fn bench_dijkstra(c: &mut Criterion) {
    let tree = quick_tree();
    c.bench_function("Dijkstra shortest path", |b| {
        b.iter(|| {
            let path = tree.dijkstra(STARTING_LOC, DESTINATION);
            assert_eq!(path.len(), EXPECTED_LENGTH);
            assert!(path.contains(&DESTINATION) && path.contains(&STARTING_LOC));
            black_box(&path);
        });
    });
}

fn bench_bfs_reversed(c: &mut Criterion) {
    let tree = quick_tree();
    c.bench_function("BFS shortest path reversed", |b| {
        b.iter(|| {
            let path = tree.bfs(DESTINATION, STARTING_LOC);
            assert_eq!(path.len(), EXPECTED_LENGTH);
            assert!(path.contains(&DESTINATION) && path.contains(&STARTING_LOC));
            black_box(&path);
        });
    });
}

fn bench_dijkstra_reversed(c: &mut Criterion) {
    let tree = quick_tree();
    c.bench_function("Dijkstra shortest path reversed", |b| {
        b.iter(|| {
            let path = tree.dijkstra(DESTINATION, STARTING_LOC);
            assert_eq!(path.len(), EXPECTED_LENGTH);
            assert!(path.contains(&DESTINATION) && path.contains(&STARTING_LOC));
            black_box(&path);
        });
    });
}

fn bench_blest_bfs(c: &mut Criterion) {
    let tree = quick_tree();
    
    // Create a mapping from NodeId to contiguous index (0..node_count)
    let node_ids: Vec<NodeId> = tree.nodes.keys().copied().collect();
    let node_to_idx: std::collections::HashMap<NodeId, u32> = 
        node_ids.iter().copied().enumerate().map(|(i, id)| (id, i as u32)).collect();
    let n = node_ids.len() as u32;
    
    // Build edge list with remapped indices (undirected)
    let mut edges = Vec::new();
    for edge in tree.edges.iter() {
        if let (Some(&u), Some(&v)) = (node_to_idx.get(&edge.start), node_to_idx.get(&edge.end)) {
            edges.push((u, v));
            edges.push((v, u));
        }
    }
    
    // Build CSC matrix
    let csc = CSCMatrix::from_edge_list(n, &edges, true).expect("Failed to build CSC");
    let bvss = BVSS::from_csc(&csc, 8, 4).expect("Failed to build BVSS");
    let config = BFSConfig::default();
    
    let rt = Runtime::new().expect("Failed to create tokio runtime");
    let mut blest_bfs = rt.block_on(BFS::new(bvss, config)).expect("Failed to init BFS");
    
    // Get source/dest indices
    let source_idx = *node_to_idx.get(&STARTING_LOC).expect("Start node not found");
    let dest_idx = *node_to_idx.get(&DESTINATION).expect("Dest node not found");

    c.bench_function("blest-bfs-rs GPU BFS", |b| {
        b.iter(|| {
            let result = blest_bfs.run_single_source(source_idx)
                .expect("BFS failed");
            assert_ne!(result.levels[dest_idx as usize], u32::MAX);
            black_box(&result.levels);
        });
    });
}

criterion_group!(
    benches,
    bench_bfs,
    bench_dijkstra,
    bench_bfs_reversed,
    bench_dijkstra_reversed,
    bench_blest_bfs
);
criterion_main!(benches);
