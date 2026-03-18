use regex::Regex;
use serde_json::Value;
use std::{collections::BTreeMap, io::Write, path::Path};

struct StatEntry {
    variant: String,
    original: String,
    type_name: String,
}

fn to_camel_case(s: &str) -> String {
    s.split('_')
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            match c.next() {
                None => String::new(),
                Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
            }
        })
        .collect()
}

/// FNV-1a hash for build-time perfect hash generation
fn fnv1a(bytes: &[u8], seed: u32) -> u32 {
    let mut h = seed;
    for &b in bytes {
        h ^= b as u32;
        h = h.wrapping_mul(0x01000193);
    }
    h
}

/// Build perfect hash using CHD algorithm
fn build_perfect_hash(keys: &[&[u8]], m: usize) -> Vec<u32> {
    let mut buckets: Vec<Vec<usize>> = vec![Vec::new(); m];
    for (i, key) in keys.iter().enumerate() {
        let h1 = fnv1a(key, 0x811c9dc5) as usize % m;
        buckets[h1].push(i);
    }
    buckets.sort_by(|a, b| b.len().cmp(&a.len()));

    let mut g = vec![0u32; m];
    let mut occupied = vec![false; m];

    for bucket in &buckets {
        if bucket.is_empty() {
            continue;
        }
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
                for slot in slots {
                    occupied[slot] = true;
                }
                break;
            }
            d += 1;
        }
    }
    g
}

fn main() {
    let data_path = "../../data/POE2_Tree.json";
    println!("cargo:rerun-if-changed={data_path}");
    let dataset = std::fs::read_to_string(data_path).unwrap();
    let root: serde_json::Map<String, Value> = serde_json::from_str(&dataset).unwrap();

    // ============ PERFECT HASH FOR NODES ============
    // Collect ALL node IDs (no pruning for now - benchmarks need full connectivity)
    const CULL_THRESHOLD: f32 = 100_000.0;  // Effectively disable pruning
    
    let passive_tree = root.get("passive_tree").and_then(|v| v.as_object()).unwrap();
    let nodes_obj = passive_tree.get("nodes").and_then(|v| v.as_object()).unwrap();
    let groups_obj = passive_tree.get("groups").and_then(|v| v.as_object()).unwrap();
    
    // Filter nodes by cull threshold at build time
    let mut node_ids: Vec<u16> = Vec::new();
    let mut node_data: BTreeMap<u16, (String, u16, u8, u16, f32, f32, String, bool)> = BTreeMap::new();
    
    for (node_id_str, nval) in nodes_obj {
        let node_id: u16 = node_id_str.parse().unwrap();
        let skill_id = nval.get("skill_id").unwrap().as_str().unwrap().to_string();
        let parent = nval.get("parent").and_then(|v| v.as_u64()).unwrap_or(0) as u16;
        let radius = nval.get("radius").and_then(|v| v.as_u64()).unwrap_or(0) as u8;
        let position = nval.get("position").and_then(|v| v.as_u64()).unwrap_or(0) as u16;
        
        // Calculate world position
        let (wx, wy) = if let Some(group) = groups_obj.get(&parent.to_string()) {
            let gx = group.get("x").unwrap().as_f64().unwrap() as f32;
            let gy = group.get("y").unwrap().as_f64().unwrap() as f32;
            (gx, gy)
        } else {
            (0.0, 0.0)
        };
        
        // Cull check at build time
        let dist = (wx * wx + wy * wy).sqrt();
        if dist < CULL_THRESHOLD {
            node_ids.push(node_id);
            node_data.insert(node_id, (skill_id, parent, radius, position, wx, wy, String::new(), false));
        }
    }
    
    node_ids.sort();
    let n = node_ids.len();
    let m = ((n as f64 * 1.23).ceil() as usize).max(n + 1);
    
    println!("cargo:warning=Perfect hash: {} nodes, table size {}", n, m);
    
    // Build perfect hash
    let node_bytes: Vec<[u8; 2]> = node_ids.iter().map(|&id| id.to_le_bytes()).collect();
    let node_refs: Vec<&[u8]> = node_bytes.iter().map(|b| b.as_slice()).collect();
    let mut keys_array = vec![b"".as_slice(); n];
    for (i, key_ref) in node_refs.iter().enumerate() {
        keys_array[i] = key_ref;
    }
    let g = build_perfect_hash(&keys_array, m);
    
    // Build lookup: perfect_index -> node_id
    let mut perfect_to_node = vec![0u16; m];
    let mut valid = vec![false; m];
    for &node_id in &node_ids {
        let key = node_id.to_le_bytes();
        let idx = get_perfect_index(&key, &g, m);
        perfect_to_node[idx] = node_id;
        valid[idx] = true;
    }
    
    // Build node_id -> perfect_index mapping
    let mut node_to_perfect = vec![usize::MAX; 66000]; // Max node_id space
    for (perfect_idx, &node_id) in perfect_to_node.iter().enumerate() {
        if valid[perfect_idx] {
            node_to_perfect[node_id as usize] = perfect_idx;
        }
    }
    
    // Build CSR adjacency list at build time (UNDIRECTED - add both directions)
    // First, collect edges from JSON
    // Size by hash table size since we index by perfect hash index
    let mut adj: Vec<Vec<u16>> = vec![Vec::new(); m];
    if let Some(nodes_obj) = passive_tree.get("nodes").and_then(|v| v.as_object()) {
        for (from_id_str, node_val) in nodes_obj {
            if let Ok(from_id) = from_id_str.parse::<u16>() {
                if let Some(from_perfect) = node_to_perfect.get(from_id as usize).copied() {
                    if from_perfect < usize::MAX && from_perfect < m {
                        if let Some(connections) = node_val.get("connections").and_then(|v| v.as_array()) {
                            for conn in connections {
                                if let Some(to_id) = conn.get("id").and_then(|v| v.as_u64()).map(|v| v as u16) {
                                    if let Some(to_perfect) = node_to_perfect.get(to_id as usize).copied() {
                                        if to_perfect < usize::MAX && to_perfect < m {
                                            // Add edge in BOTH directions (undirected graph)
                                            adj[from_perfect].push(to_id);
                                            adj[to_perfect].push(from_id);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    
    // Sort neighbors for each node (for deterministic BFS)
    for neighbors in &mut adj {
        neighbors.sort();
    }
    
    // Convert to CSR format (sized by hash table)
    let mut offsets: Vec<usize> = Vec::with_capacity(m + 1);
    let mut neighbors_flat: Vec<u16> = Vec::new();
    offsets.push(0);
    for neighbors in &adj {
        neighbors_flat.extend(neighbors);
        offsets.push(neighbors_flat.len());
    }
    
    println!("cargo:warning=CSR: {} nodes, {} edges", n, neighbors_flat.len());
    
    // Generate node_lookup.rs
    let lookup_path = Path::new("src/node_lookup.rs");
    let mut file = std::fs::File::create(lookup_path).unwrap();
    
    writeln!(file, "// @generated by build.rs - DO NOT EDIT").unwrap();
    writeln!(file, "//! Perfect hash lookup for POE passive tree nodes").unwrap();
    writeln!(file).unwrap();
    writeln!(file, "/// Number of nodes (after pruning)").unwrap();
    writeln!(file, "pub const NODE_COUNT: usize = {};", n).unwrap();
    writeln!(file, "/// Perfect hash table size").unwrap();
    writeln!(file, "pub const HASH_TABLE_SIZE: usize = {};", m).unwrap();
    writeln!(file).unwrap();
    writeln!(file, "/// Displacement array (G)").unwrap();
    writeln!(file, "pub const G: [u32; {}] = [", m).unwrap();
    for (i, &val) in g.iter().enumerate() {
        if i % 16 == 0 { write!(file, "    ").unwrap(); }
        write!(file, "{}, ", val).unwrap();
        if (i + 1) % 16 == 0 { writeln!(file).unwrap(); }
    }
    writeln!(file, "];").unwrap();
    writeln!(file).unwrap();
    writeln!(file, "/// Perfect index -> NodeId mapping").unwrap();
    writeln!(file, "pub const PERFECT_TO_NODE: [u16; {}] = [", m).unwrap();
    for (i, &val) in perfect_to_node.iter().enumerate() {
        if i % 16 == 0 { write!(file, "    ").unwrap(); }
        write!(file, "{}, ", val).unwrap();
        if (i + 1) % 16 == 0 { writeln!(file).unwrap(); }
    }
    writeln!(file, "];").unwrap();
    writeln!(file).unwrap();
    writeln!(file, "/// Validity bitmap").unwrap();
    writeln!(file, "pub const VALID: [bool; {}] = [", m).unwrap();
    for (i, &val) in valid.iter().enumerate() {
        if i % 16 == 0 { write!(file, "    ").unwrap(); }
        write!(file, "{}, ", val).unwrap();
        if (i + 1) % 16 == 0 { writeln!(file).unwrap(); }
    }
    writeln!(file, "];").unwrap();
    writeln!(file).unwrap();
    writeln!(file, "/// CSR adjacency list: neighbor offsets").unwrap();
    writeln!(file, "pub const ADJ_OFFSETS: [usize; {}] = [", m + 1).unwrap();
    for (i, &val) in offsets.iter().enumerate() {
        if i % 16 == 0 { write!(file, "    ").unwrap(); }
        write!(file, "{}, ", val).unwrap();
        if (i + 1) % 16 == 0 { writeln!(file).unwrap(); }
    }
    writeln!(file, "];").unwrap();
    writeln!(file).unwrap();
    writeln!(file, "/// CSR adjacency list: flattened neighbor list").unwrap();
    writeln!(file, "pub const ADJ_NEIGHBORS: [u16; {}] = [", neighbors_flat.len()).unwrap();
    for (i, &val) in neighbors_flat.iter().enumerate() {
        if i % 16 == 0 { write!(file, "    ").unwrap(); }
        write!(file, "{}, ", val).unwrap();
        if (i + 1) % 16 == 0 { writeln!(file).unwrap(); }
    }
    writeln!(file, "];").unwrap();
    writeln!(file).unwrap();
    writeln!(file, "#[inline]").unwrap();
    writeln!(file, "#[must_use]").unwrap();
    writeln!(file, "pub const fn get_perfect_index(key: &[u8]) -> usize {{").unwrap();
    writeln!(file, "    let h1 = (fnv1a(key, 0x811c9dc5) as usize) % HASH_TABLE_SIZE;").unwrap();
    writeln!(file, "    let d = G[h1];").unwrap();
    writeln!(file, "    fnv1a(key, d) as usize % HASH_TABLE_SIZE").unwrap();
    writeln!(file, "}}").unwrap();
    writeln!(file).unwrap();
    writeln!(file, "#[inline]").unwrap();
    writeln!(file, "const fn fnv1a(bytes: &[u8], seed: u32) -> u32 {{").unwrap();
    writeln!(file, "    let mut h = seed;").unwrap();
    writeln!(file, "    let mut i = 0;").unwrap();
    writeln!(file, "    while i < bytes.len() {{").unwrap();
    writeln!(file, "        h ^= bytes[i] as u32;").unwrap();
    writeln!(file, "        h = h.wrapping_mul(0x01000193);").unwrap();
    writeln!(file, "        i += 1;").unwrap();
    writeln!(file, "    }}").unwrap();
    writeln!(file, "    h").unwrap();
    writeln!(file, "}}").unwrap();
    
    println!("cargo:warning=Generated node_lookup.rs");

    // ============ STATS (original build.rs logic) ============
    let passive_skills = root.get("passive_skills").and_then(|v| v.as_object()).unwrap();
    let mut stats: BTreeMap<String, StatEntry> = BTreeMap::new();
    let underscore_re = Regex::new(r"_+").unwrap();
    let sign_re = Regex::new(r"^(?P<base>.*?)(?:_)?(?P<sign>(\+%|-%|\+|\-|\*|/))$").unwrap();

    for (_, obj) in passive_skills {
        if let Some(stats_obj) = obj.get("stats").and_then(|v| v.as_object()) {
            for key in stats_obj.keys() {
                if key.chars().any(|c| c.is_ascii_digit()) {
                    continue;
                }
                let (base_raw, type_name) = if let Some(caps) = sign_re.captures(key) {
                    let base = caps.name("base").unwrap().as_str();
                    let sign = caps.name("sign").unwrap().as_str();
                    let t = match sign {
                        "+" => "Plus", "-" => "Minus", "*" => "Multiply", "/" => "Divide",
                        "+%" => "PlusPercentage", "-%" => "MinusPercentage", _ => "Other",
                    };
                    (base, t)
                } else {
                    (key.as_str(), "Other")
                };
                let sanitized_base = base_raw.replace(&['+', '%', '-'][..], "");
                let collapsed = underscore_re.replace_all(&sanitized_base, "_");
                let trimmed = collapsed.trim_matches('_').to_string();
                if trimmed.is_empty() { continue; }
                let variant = to_camel_case(&trimmed);
                stats.entry(variant.clone()).or_insert(StatEntry {
                    variant,
                    original: key.to_string(),
                    type_name: type_name.to_string(),
                });
            }
        }
    }

    let dest_path = Path::new("src/stats/stat.rs");
    let mut file = std::fs::File::create(dest_path).unwrap();
    writeln!(file, "// @generated by build.rs").unwrap();
    writeln!(file, "use super::arithmetic::*;").unwrap();
    writeln!(file, "use serde::{{Deserialize, de::{{Deserializer, Error}}}};").unwrap();
    writeln!(file, "use std::collections::HashMap;").unwrap();
    writeln!(file).unwrap();
    writeln!(file, "#[derive(Debug, Clone)]").unwrap();
    writeln!(file, "pub enum Stat {{").unwrap();
    for entry in stats.values() {
        writeln!(file, "    {}({}),", entry.variant, entry.type_name).unwrap();
    }
    writeln!(file, "    Unknown(String, f32),").unwrap();
    writeln!(file, "}}").unwrap();
    writeln!(file).unwrap();
    writeln!(file, "impl Stat {{").unwrap();
    writeln!(file, "    pub fn from_key_value(k: &str, v: f64) -> Self {{").unwrap();
    writeln!(file, "        match k {{").unwrap();
    for entry in stats.values() {
        writeln!(file, "            \"{}\" => Stat::{}({}(v as f32)),", entry.original, entry.variant, entry.type_name).unwrap();
    }
    writeln!(file, "            _ => Stat::Unknown(k.to_string(), v as f32),").unwrap();
    writeln!(file, "        }}").unwrap();
    writeln!(file, "    }}").unwrap();
    writeln!(file, "    pub fn as_str(&self) -> &str {{").unwrap();
    writeln!(file, "        match self {{").unwrap();
    for entry in stats.values() {
        writeln!(file, "            Stat::{}(_) => \"{}\",", entry.variant, entry.original).unwrap();
    }
    writeln!(file, "            Stat::Unknown(s, _) => s.as_str(),").unwrap();
    writeln!(file, "        }}").unwrap();
    writeln!(file, "    }}").unwrap();
    writeln!(file, "    pub fn value(&self) -> f32 {{").unwrap();
    writeln!(file, "        match self {{").unwrap();
    for entry in stats.values() {
        writeln!(file, "            Stat::{}(v) => v.0,", entry.variant).unwrap();
    }
    writeln!(file, "            Stat::Unknown(_, v) => *v,").unwrap();
    writeln!(file, "        }}").unwrap();
    writeln!(file, "    }}").unwrap();
    writeln!(file, "}}").unwrap();
    writeln!(file).unwrap();
    writeln!(file, "impl<'de> Deserialize<'de> for Stat {{").unwrap();
    writeln!(file, "    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>").unwrap();
    writeln!(file, "    where D: Deserializer<'de>,").unwrap();
    writeln!(file, "    {{").unwrap();
    writeln!(file, "        let key_value: HashMap<String, u16> = Deserialize::deserialize(deserializer)?;").unwrap();
    writeln!(file, "        for (k, v) in key_value.into_iter() {{").unwrap();
    writeln!(file, "            return Ok(match k.as_str() {{").unwrap();
    for entry in stats.values() {
        writeln!(file, "                \"{}\" => Stat::{}({}(v as f32)),", entry.original, entry.variant, entry.type_name).unwrap();
    }
    writeln!(file, "                _ => Stat::Unknown(k, v as f32),").unwrap();
    writeln!(file, "            }});").unwrap();
    writeln!(file, "        }}").unwrap();
    writeln!(file, "        Err(Error::custom(\"Expected at least one stat\"))").unwrap();
    writeln!(file, "    }}").unwrap();
    writeln!(file, "}}").unwrap();
    println!("cargo:warning=Generated stat.rs");
}

fn get_perfect_index(key: &[u8], g: &[u32], m: usize) -> usize {
    let h1 = fnv1a(key, 0x811c9dc5) as usize % m;
    let d = g[h1];
    fnv1a(key, d) as usize % m
}
