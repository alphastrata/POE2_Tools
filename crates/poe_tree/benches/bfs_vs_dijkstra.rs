use criterion::{criterion_group, criterion_main, Criterion};
use poe_tree::{quick_tree, type_wrappings::NodeId};
use blest_bfs_rs::{BFS, BFSConfig, BVSS, CSCMatrix};
use tokio::runtime::Runtime;
use std::hint::black_box;
use std::collections::{HashMap, VecDeque};

const DESTINATION: NodeId = 62439; // enraged reaver
const STARTING_LOC: NodeId = 4739; // lhs side starting sorc node
const EXPECTED_LENGTH: usize = 31;

fn bench_bfs(c: &mut Criterion) {
    let tree = quick_tree();
    c.bench_function("poe_tree BFS", |b| {
        b.iter(|| {
            let path = tree.bfs(STARTING_LOC, DESTINATION);
            assert_eq!(path.len(), EXPECTED_LENGTH);
            black_box(&path);
        });
    });
}

fn bench_dijkstra(c: &mut Criterion) {
    let tree = quick_tree();
    c.bench_function("poe_tree Dijkstra", |b| {
        b.iter(|| {
            let path = tree.dijkstra(STARTING_LOC, DESTINATION);
            assert_eq!(path.len(), EXPECTED_LENGTH);
            black_box(&path);
        });
    });
}

/// Naive CPU BFS using blest-bfs-rs data structures (no GPU)
fn bench_blest_naive_bfs(c: &mut Criterion) {
    let tree = quick_tree();
    
    // Build adjacency list from tree edges
    let mut adj: HashMap<u32, Vec<u32>> = HashMap::new();
    for edge in tree.edges.iter() {
        adj.entry(edge.start as u32).or_default().push(edge.end as u32);
        adj.entry(edge.end as u32).or_default().push(edge.start as u32);
    }
    
    c.bench_function("blest naive CPU BFS", |b| {
        b.iter(|| {
            let mut visited = vec![false; 66000];
            let mut queue = VecDeque::new();
            let mut parent: HashMap<u32, u32> = HashMap::new();
            
            queue.push_back(STARTING_LOC as u32);
            visited[STARTING_LOC as usize] = true;
            
            while let Some(current) = queue.pop_front() {
                if current == DESTINATION as u32 {
                    break;
                }
                if let Some(neighbors) = adj.get(&current) {
                    for &next in neighbors {
                        if !visited[next as usize] {
                            visited[next as usize] = true;
                            parent.insert(next, current);
                            queue.push_back(next);
                        }
                    }
                }
            }
            
            // Reconstruct path
            let mut path = vec![DESTINATION as u32];
            let mut step = DESTINATION as u32;
            while let Some(&prev) = parent.get(&step) {
                path.push(prev);
                step = prev;
            }
            path.reverse();
            
            assert_eq!(path.len(), EXPECTED_LENGTH);
            black_box(&path);
        });
    });
}

fn bench_blest_gpu_bfs(c: &mut Criterion) {
    let tree = quick_tree();

    // Create mapping from NodeId to contiguous index
    let node_ids: Vec<NodeId> = tree.iter_nodes().map(|(id, _)| id).collect();
    let node_to_idx: HashMap<NodeId, u32> =
        node_ids.iter().copied().enumerate().map(|(i, id)| (id, i as u32)).collect();
    let n = node_ids.len() as u32;
    
    // Build edge list with remapped indices
    let mut edges = Vec::new();
    for edge in tree.edges.iter() {
        if let (Some(&u), Some(&v)) = (node_to_idx.get(&edge.start), node_to_idx.get(&edge.end)) {
            edges.push((u, v));
            edges.push((v, u));
        }
    }
    
    // Build CSC matrix and BVSS
    let csc = CSCMatrix::from_edge_list(n, &edges, true).expect("Failed to build CSC");
    let bvss = BVSS::from_csc(&csc, 8, 4).expect("Failed to build BVSS");
    let config = BFSConfig::default();
    
    let rt = Runtime::new().expect("Failed to create tokio runtime");
    let mut blest_bfs = rt.block_on(BFS::new(bvss, config)).expect("Failed to init BFS");
    
    let source_idx = *node_to_idx.get(&STARTING_LOC).expect("Start node not found");
    let dest_idx = *node_to_idx.get(&DESTINATION).expect("Dest node not found");

    c.bench_function("blest GPU BFS", |b| {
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
    bench_blest_naive_bfs,
    bench_blest_gpu_bfs
);
criterion_main!(benches);
