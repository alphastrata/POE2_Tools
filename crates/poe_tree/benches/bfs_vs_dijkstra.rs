use criterion::{black_box, criterion_group, criterion_main, Criterion};
use poe_tree::{quick_tree, type_wrappings::NodeId};
use blest_bfs_rs::{BFS, BFSConfig, BVSS, CSCMatrix};
use tokio::runtime::Runtime;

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
    let n = tree.nodes.len() as u32;
    
    // Build edge list (undirected)
    let mut edges = Vec::new();
    for edge in tree.edges.iter() {
        edges.push((edge.start as u32, edge.end as u32));
        edges.push((edge.end as u32, edge.start as u32));
    }
    
    // Build CSC matrix
    let csc = CSCMatrix::from_edge_list(n, &edges, true).expect("Failed to build CSC");
    let bvss = BVSS::from_csc(&csc, 8, 4).expect("Failed to build BVSS");
    let config = BFSConfig::default();
    
    let rt = Runtime::new().expect("Failed to create tokio runtime");
    let mut blest_bfs = rt.block_on(BFS::new(bvss, config)).expect("Failed to init BFS");

    c.bench_function("blest-bfs-rs GPU BFS", |b| {
        b.iter(|| {
            let result = rt.block_on(blest_bfs.run_single_source(STARTING_LOC as u32))
                .expect("BFS failed");
            assert_ne!(result.levels[DESTINATION as usize], u32::MAX);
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
