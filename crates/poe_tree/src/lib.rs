pub mod character;
pub mod consts;
pub mod coordinates;
pub mod debug_utils;
pub mod edges;
pub mod exploration;
pub mod filtering;
pub mod node_lookup;
pub mod nodes;
pub mod pathfinding;
pub mod pob_utils;
pub mod skills;
pub mod stats;
pub mod type_wrappings;

use ahash::{AHashMap, AHashSet, HashSet, HashSetExt};
use consts::{CHAR_START_NODES, ORBIT_RADII, ORBIT_SLOTS};
use debug_utils::format_bytes;
use edges::Edge;
use nodes::PoeNode;
use skills::PassiveSkill;
use stats::Stat;
use type_wrappings::{GroupId, NodeId};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{mem::size_of, time::Instant};

pub mod prelude {}
pub mod optimiser;

/// PassiveTree with perfect hash node storage
#[derive(Debug, Clone)]
pub struct PassiveTree {
    pub groups: AHashMap<GroupId, coordinates::Group>,
    /// Node data stored in parallel arrays indexed by perfect hash
    pub node_skill_ids: Vec<String>,
    pub node_parents: Vec<u16>,
    pub node_radii: Vec<u8>,
    pub node_positions: Vec<u16>,
    pub node_wx: Vec<f32>,
    pub node_wy: Vec<f32>,
    pub node_names: Vec<String>,
    pub node_notables: Vec<bool>,
    pub node_active: Vec<bool>,
    pub edges: AHashSet<Edge>,
    pub passive_skills: AHashMap<String, skills::PassiveSkill>,
}

impl Default for PassiveTree {
    fn default() -> Self {
        Self {
            groups: AHashMap::new(),
            node_skill_ids: Vec::new(),
            node_parents: Vec::new(),
            node_radii: Vec::new(),
            node_positions: Vec::new(),
            node_wx: Vec::new(),
            node_wy: Vec::new(),
            node_names: Vec::new(),
            node_notables: Vec::new(),
            node_active: Vec::new(),
            edges: AHashSet::new(),
            passive_skills: AHashMap::new(),
        }
    }
}

impl PassiveTree {
    /// Get node ID at perfect hash index
    #[inline]
    pub fn node_id_at(&self, idx: usize) -> NodeId {
        node_lookup::PERFECT_TO_NODE[idx]
    }
    
    /// Check if perfect hash index is valid
    #[inline]
    pub fn is_valid_index(&self, idx: usize) -> bool {
        node_lookup::VALID[idx]
    }
    
    /// Get node data by perfect hash index (fastest - no hashing)
    #[inline]
    pub fn node_by_index(&self, idx: usize) -> Option<PoeNodeRef> {
        if node_lookup::VALID[idx] {
            Some(PoeNodeRef {
                node_id: node_lookup::PERFECT_TO_NODE[idx],
                skill_id: &self.node_skill_ids[idx],
                parent: self.node_parents[idx],
                radius: self.node_radii[idx],
                position: self.node_positions[idx],
                name: &self.node_names[idx],
                is_notable: self.node_notables[idx],
                wx: self.node_wx[idx],
                wy: self.node_wy[idx],
                active: self.node_active[idx],
            })
        } else {
            None
        }
    }
    
    /// Get node by NodeId using perfect hash (O(1))
    #[inline]
    pub fn get_node(&self, node_id: NodeId) -> Option<PoeNodeRef> {
        let key = node_id.to_le_bytes();
        let idx = node_lookup::get_perfect_index(&key);
        if node_lookup::VALID[idx] && node_lookup::PERFECT_TO_NODE[idx] == node_id {
            Some(PoeNodeRef {
                node_id: node_lookup::PERFECT_TO_NODE[idx],
                skill_id: &self.node_skill_ids[idx],
                parent: self.node_parents[idx],
                radius: self.node_radii[idx],
                position: self.node_positions[idx],
                name: &self.node_names[idx],
                is_notable: self.node_notables[idx],
                wx: self.node_wx[idx],
                wy: self.node_wy[idx],
                active: self.node_active[idx],
            })
        } else {
            None
        }
    }
    
    /// Iterate over all valid nodes
    pub fn iter_nodes(&self) -> impl Iterator<Item = (NodeId, PoeNodeRef)> + '_ {
        (0..node_lookup::HASH_TABLE_SIZE)
            .filter(|&i| node_lookup::VALID[i])
            .map(move |i| {
                let node_id = node_lookup::PERFECT_TO_NODE[i];
                let node = PoeNodeRef {
                    node_id,
                    skill_id: &self.node_skill_ids[i],
                    parent: self.node_parents[i],
                    radius: self.node_radii[i],
                    position: self.node_positions[i],
                    name: &self.node_names[i],
                    is_notable: self.node_notables[i],
                    wx: self.node_wx[i],
                    wy: self.node_wy[i],
                    active: self.node_active[i],
                };
                (node_id, node)
            })
    }
}

/// Immutable reference to a node (avoids cloning)
#[derive(Clone, Copy)]
pub struct PoeNodeRef<'a> {
    pub node_id: NodeId,
    pub skill_id: &'a str,
    pub parent: NodeId,
    pub radius: u8,
    pub position: NodeId,
    pub name: &'a str,
    pub is_notable: bool,
    pub wx: f32,
    pub wy: f32,
    pub active: bool,
}

impl<'a> PoeNodeRef<'a> {
    pub fn distance_to_origin(&self) -> f32 {
        (self.wx * self.wx + self.wy * self.wy).sqrt()
    }

    pub fn as_passive_skill(&self, tree: &'a PassiveTree) -> &'a PassiveSkill {
        tree.passive_skills.get(self.skill_id).unwrap_or_else(|| {
            // For nodes without skills (e.g., mastery nodes), return a dummy skill
            // This should be rare in normal usage
            static DUMMY_SKILL: std::sync::OnceLock<PassiveSkill> = std::sync::OnceLock::new();
            DUMMY_SKILL.get_or_init(|| PassiveSkill::default())
        })
    }
    
    pub fn try_as_passive_skill(&self, tree: &'a PassiveTree) -> Option<&'a PassiveSkill> {
        tree.passive_skills.get(self.skill_id)
    }
}

pub fn quick_tree() -> PassiveTree {
    let file = std::fs::File::open("data/POE2_Tree.json")
        .or_else(|_| std::fs::File::open("../../data/POE2_Tree.json"))
        .unwrap();
    let reader = std::io::BufReader::new(file);
    let tree_data: serde_json::Value = serde_json::from_reader(reader).unwrap();
    PassiveTree::from_value(&tree_data).unwrap()
}

impl PassiveTree {
    const CULL_NODES_AFTER_THIS: f32 = 100_000.0;  // Effectively disable pruning

    pub fn branches(&self, active_nodes: &HashSet<NodeId>) -> HashSet<NodeId> {
        let mut branch_nodes = HashSet::new();
        active_nodes
            .iter()
            .filter(|node| self.neighbors(**node).count() >= 3)
            .for_each(|node| {
                branch_nodes.insert(*node);
            });
        branch_nodes
    }

    /// Tree is already pruned at build time!
    pub fn remove_hidden(&mut self) {
        // No-op: pruning happens at build time
        log::debug!("Tree already pruned at build time");
    }

    pub fn from_value(val: &Value) -> Result<Self, serde_json::Error> {
        use serde::de::Error;
        
        let groups: AHashMap<GroupId, coordinates::Group> = val
            .get("passive_tree")
            .and_then(|tree| tree.get("groups"))
            .and_then(|groups| groups.as_object())
            .map(|obj| {
                obj.iter()
                    .filter_map(|(gid, gval)| {
                        let gid = gid.parse::<NodeId>().ok()?;
                        let x = gval.get("x")?.as_f64()? as f32;
                        let y = gval.get("y")?.as_f64()? as f32;
                        Some((
                            gid,
                            coordinates::Group { x, y },
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default();

        let passive_skills: AHashMap<String, skills::PassiveSkill> = val
            .get("passive_skills")
            .and_then(|ps| ps.as_object())
            .map(|obj| {
                obj.iter()
                    .filter_map(|(skill_id, skill_val)| {
                        if skill_val.get("is_just_icon").is_some() {
                            return None;
                        }
                        let stats_json = skill_val.get("stats")?;
                        match serde_json::from_value::<PassiveSkill>(skill_val.clone()) {
                            Ok(mut skill) => {
                                if let Some(stats_map) = stats_json.as_object() {
                                    for (k, v) in stats_map {
                                        if let Some(n) = v.as_f64() {
                                            skill.stats.push(Stat::from_key_value(k, n));
                                        }
                                    }
                                }
                                Some((skill_id.clone(), skill))
                            }
                            Err(e) => {
                                log::error!("Failed to parse skill {skill_id}: {e}");
                                None
                            }
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();

        // Initialize node arrays with perfect hash table size
        let table_size = node_lookup::HASH_TABLE_SIZE;
        let mut node_skill_ids = vec![String::new(); table_size];
        let mut node_parents = vec![0u16; table_size];
        let mut node_radii = vec![0u8; table_size];
        let mut node_positions = vec![0u16; table_size];
        let mut node_wx = vec![0.0f32; table_size];
        let mut node_wy = vec![0.0f32; table_size];
        let mut node_names = vec![String::new(); table_size];
        let mut node_notables = vec![false; table_size];
        let mut node_active = vec![false; table_size];

        // Parse nodes into perfect hash positions
        if let Some(nodes_obj) = val
            .get("passive_tree")
            .and_then(|t| t.get("nodes"))
            .and_then(|n| n.as_object())
        {
            for (node_id_str, nval) in nodes_obj {
                let node_id: NodeId = node_id_str.parse::<u16>()
                    .map_err(|e| serde_json::Error::custom(format!("Invalid node_id: {}: {}", node_id_str, e)))?;
                let key = node_id.to_le_bytes();
                let idx = node_lookup::get_perfect_index(&key);

                if !node_lookup::VALID[idx] || node_lookup::PERFECT_TO_NODE[idx] != node_id {
                    continue; // Node was pruned at build time
                }

                let skill_id = nval.get("skill_id")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| serde_json::Error::custom("Missing skill_id"))?
                    .to_string();
                let parent = nval.get("parent").and_then(|v| v.as_u64()).unwrap_or(0) as NodeId;
                let radius = nval.get("radius").and_then(|v| v.as_u64()).unwrap_or(0) as u8;
                let position = nval.get("position").and_then(|v| v.as_u64()).unwrap_or(0) as NodeId;

                let (wx, wy) = {
                    let mut wx_wy = (0.0, 0.0);
                    if let Some(group) = groups.get(&parent) {
                        let result = calculate_world_position(group, radius, position);
                        wx_wy = result;
                    }
                    wx_wy
                };

                if let Some(skill) = passive_skills.get(&skill_id) {
                    node_skill_ids[idx] = skill_id.clone();
                    node_parents[idx] = parent;
                    node_radii[idx] = radius;
                    node_positions[idx] = position;
                    node_wx[idx] = wx;
                    node_wy[idx] = wy;
                    node_names[idx] = skill.name().to_string();
                    node_notables[idx] = skill.is_notable();
                } else {
                    // Node exists but skill doesn't (e.g., mastery nodes)
                    node_skill_ids[idx] = skill_id.clone();
                    node_parents[idx] = parent;
                    node_radii[idx] = radius;
                    node_positions[idx] = position;
                    node_wx[idx] = wx;
                    node_wy[idx] = wy;
                    node_names[idx] = skill_id.clone();  // Use skill_id as name
                    node_notables[idx] = false;
                }
            }
        }

        let edges: AHashSet<Edge> = match val.get("passive_tree") {
            Some(tree) => match tree.get("nodes") {
                Some(nodes) => match nodes.as_object() {
                    Some(obj) => obj
                        .iter()
                        .flat_map(|(from_id, node)| {
                            let from_id = match from_id.parse::<NodeId>() {
                                Ok(id) => id,
                                Err(e) => {
                                    eprintln!("Failed to parse from_id `{from_id}`: {e}");
                                    panic!("Invalid from_id in data");
                                }
                            };
                            match node.get("connections") {
                                Some(cons) => cons.as_array()
                                    .map(|array| array.iter().filter_map(move |connection| {
                                        connection.get("id")
                                            .and_then(|id| id.as_u64())
                                            .map(|to_id| Edge {
                                                start: from_id,
                                                end: to_id as NodeId,
                                            })
                                    }))
                                    .into_iter()
                                    .flatten()
                                    .collect(),
                                None => AHashSet::new(),
                            }
                        })
                        .collect(),
                    None => AHashSet::new(),
                },
                None => AHashSet::new(),
            },
            None => AHashSet::new(),
        };

        Ok(PassiveTree {
            groups,
            node_skill_ids,
            node_parents,
            node_radii,
            node_positions,
            node_wx,
            node_wy,
            node_names,
            node_notables,
            node_active,
            edges,
            passive_skills,
        })
    }

    fn passive_for_node(&self, arg: &PoeNodeRef) -> &PassiveSkill {
        self.passive_skills.get(arg.skill_id).unwrap()
    }
}

pub fn calculate_world_position(
    group: &coordinates::Group,
    radius: u8,
    position: NodeId,
) -> (f32, f32) {
    use consts::{ORBIT_RADII, ORBIT_SLOTS};
    let r = radius as usize;
    let position = position as usize;
    let radius_value = ORBIT_RADII.get(r).unwrap_or_else(|| {
        panic!(
            "Failed to retrieve radius for r={} with position={} and group coordinates=({}, {})",
            r, position, group.x, group.y
        )
    });

    let slots = ORBIT_SLOTS.get(r).copied().unwrap_or_else(|| {
        eprintln!(
            "Failed to retrieve slots for r={} with position={} and group coordinates=({}, {})",
            radius, position, group.x, group.y
        );
        eprintln!("Defaulting to 60 slots.");
        60
    }) as f32;

    let angle = match slots as NodeId {
        16 => {
            const PREDEFINED_16: [f32; 16] = [
                0.0, 30.0, 45.0, 60.0, 90.0, 120.0, 135.0, 150.0, 180.0, 210.0, 225.0, 240.0,
                270.0, 300.0, 315.0, 330.0,
            ];
            PREDEFINED_16[position % 16]
        }
        24 => {
            const PREDEFINED_24: [f32; 24] = [
                0.0, 15.0, 30.0, 45.0, 60.0, 75.0, 90.0, 105.0, 120.0, 135.0, 150.0, 165.0,
                180.0, 195.0, 210.0, 225.0, 240.0, 255.0, 270.0, 285.0, 300.0, 315.0, 330.0, 345.0,
            ];
            PREDEFINED_24[position % 24]
        }
        72 => (position as f32 / slots) * 360.0,
        144 => (position as f32 / slots) * 360.0,
        _ => (position as f32 / slots) * 360.0,
    };

    let angle_rad = angle.to_radians();
    let wx = group.x + radius_value * angle_rad.cos();
    let wy = group.y + radius_value * angle_rad.sin();
    (wx, wy)
}
