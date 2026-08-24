//! Portable, deterministic event/condition/action behavior graphs.
//!
//! `lantern_behavior 1` is the compact linear authoring format shipped by
//! Lantern Studio 0.1.1. The Engine keeps accepting it and migrates it to the
//! graph model in memory. `lantern_behavior 2` is the shared Engine/Studio
//! contract with stable node, port, edge, group, and metadata identities.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt;

use crate::{Vec3, World3D, WorldCommand, WorldRuntime};

pub const BEHAVIOR_ASSET_VERSION: u32 = 2;
pub const BEHAVIOR_V1_HEADER: &str = "lantern_behavior 1";
pub const BEHAVIOR_V2_HEADER: &str = "lantern_behavior 2";
pub const MAX_BEHAVIOR_SOURCE_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_BEHAVIOR_NODES: usize = 4096;
pub const MAX_BEHAVIOR_EDGES: usize = 16_384;
pub const MAX_BEHAVIOR_GROUPS: usize = 1024;
pub const MAX_BEHAVIOR_DIAGNOSTICS: usize = 256;
pub const DEFAULT_BEHAVIOR_STEP_BUDGET: usize = 2048;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BehaviorSourceVersion {
    V1,
    V2,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BehaviorParseReport {
    pub asset: BehaviorAsset,
    pub source_version: BehaviorSourceVersion,
    pub migration_notes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BehaviorAsset {
    pub version: u32,
    pub id: String,
    pub metadata: BehaviorMetadata,
    pub nodes: Vec<BehaviorNode>,
    pub edges: Vec<BehaviorEdge>,
    pub groups: Vec<BehaviorGroup>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BehaviorMetadata {
    pub name: String,
    pub description: String,
    pub values: BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BehaviorNode {
    pub id: String,
    pub kind: BehaviorNodeKind,
    pub position: [f32; 2],
    pub label: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum BehaviorNodeKind {
    GameStart,
    Timer {
        seconds: f32,
    },
    Signal {
        signal: String,
    },
    TriggerEnter {
        trigger: String,
    },
    TriggerExit {
        trigger: String,
    },
    Interaction {
        target: String,
    },
    Sequence,
    Branch,
    Parallel,
    Wait {
        seconds: f32,
    },
    Once {
        key: String,
    },
    Gate {
        key: String,
        open_when: bool,
    },
    Reroute,
    FlagEquals {
        key: String,
        value: bool,
    },
    CounterAtLeast {
        key: String,
        value: i32,
    },
    EntityVisible {
        id: String,
        value: bool,
    },
    EntityEnabled {
        id: String,
        value: bool,
    },
    EntityHasTag {
        id: String,
        tag: String,
    },
    ReferenceExists {
        kind: BehaviorReferenceKind,
        id: String,
    },
    WorldAction(WorldCommand),
    HostEffect(BehaviorHostEffect),
    Comment {
        text: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BehaviorReferenceKind {
    Entity,
    Spawn,
    Light,
    Trigger,
    Interaction,
    Transition,
    Sequence,
    CameraProfile,
    ControllerProfile,
    Asset,
    Signal,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BehaviorHostEffect {
    PlaySound { id: String },
    ShowDialogue { id: String },
    ShowUi { id: String },
    HideUi { id: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BehaviorEdge {
    pub id: String,
    pub from_node: String,
    pub from_port: String,
    pub to_node: String,
    pub to_port: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BehaviorGroup {
    pub id: String,
    pub label: String,
    pub node_ids: Vec<String>,
    pub collapsed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BehaviorPortDirection {
    Input,
    Output,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BehaviorPortType {
    Flow,
    Bool,
    Int,
    Float,
    Text,
    Vec3,
    Entity,
    Asset,
    Signal,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BehaviorPort {
    pub id: &'static str,
    pub label: &'static str,
    pub direction: BehaviorPortDirection,
    pub value_type: BehaviorPortType,
    pub required: bool,
    pub multiple: bool,
}

impl BehaviorPort {
    const fn input(
        id: &'static str,
        label: &'static str,
        value_type: BehaviorPortType,
        required: bool,
    ) -> Self {
        Self {
            id,
            label,
            direction: BehaviorPortDirection::Input,
            value_type,
            required,
            multiple: false,
        }
    }

    const fn output(
        id: &'static str,
        label: &'static str,
        value_type: BehaviorPortType,
        multiple: bool,
    ) -> Self {
        Self {
            id,
            label,
            direction: BehaviorPortDirection::Output,
            value_type,
            required: false,
            multiple,
        }
    }
}

impl BehaviorNodeKind {
    pub fn family(&self) -> BehaviorNodeFamily {
        match self {
            Self::GameStart
            | Self::Timer { .. }
            | Self::Signal { .. }
            | Self::TriggerEnter { .. }
            | Self::TriggerExit { .. }
            | Self::Interaction { .. } => BehaviorNodeFamily::Event,
            Self::Sequence
            | Self::Branch
            | Self::Parallel
            | Self::Wait { .. }
            | Self::Once { .. }
            | Self::Gate { .. }
            | Self::Reroute => BehaviorNodeFamily::Flow,
            Self::FlagEquals { .. }
            | Self::CounterAtLeast { .. }
            | Self::EntityVisible { .. }
            | Self::EntityEnabled { .. }
            | Self::EntityHasTag { .. }
            | Self::ReferenceExists { .. } => BehaviorNodeFamily::Condition,
            Self::WorldAction(_) | Self::HostEffect(_) => BehaviorNodeFamily::Action,
            Self::Comment { .. } => BehaviorNodeFamily::Organization,
        }
    }

    pub fn ports(&self) -> Vec<BehaviorPort> {
        let flow_in = || BehaviorPort::input("in", "In", BehaviorPortType::Flow, true);
        let flow_out = || BehaviorPort::output("out", "Out", BehaviorPortType::Flow, true);
        match self {
            Self::GameStart
            | Self::Timer { .. }
            | Self::Signal { .. }
            | Self::TriggerEnter { .. }
            | Self::TriggerExit { .. }
            | Self::Interaction { .. } => vec![flow_out()],
            Self::Branch => vec![
                flow_in(),
                BehaviorPort::input("condition", "Condition", BehaviorPortType::Bool, true),
                BehaviorPort::output("true", "True", BehaviorPortType::Flow, true),
                BehaviorPort::output("false", "False", BehaviorPortType::Flow, true),
            ],
            Self::Sequence | Self::Parallel => vec![flow_in(), flow_out()],
            Self::Wait { .. } | Self::Once { .. } | Self::Gate { .. } | Self::Reroute => {
                vec![flow_in(), flow_out()]
            }
            Self::FlagEquals { .. }
            | Self::CounterAtLeast { .. }
            | Self::EntityVisible { .. }
            | Self::EntityEnabled { .. }
            | Self::EntityHasTag { .. }
            | Self::ReferenceExists { .. } => vec![
                BehaviorPort::input("in", "In", BehaviorPortType::Flow, false),
                BehaviorPort::output("true", "True", BehaviorPortType::Flow, true),
                BehaviorPort::output("false", "False", BehaviorPortType::Flow, true),
                BehaviorPort::output("value", "Value", BehaviorPortType::Bool, true),
            ],
            Self::WorldAction(_) | Self::HostEffect(_) => vec![flow_in(), flow_out()],
            Self::Comment { .. } => Vec::new(),
        }
    }

    pub fn title(&self) -> &'static str {
        match self {
            Self::GameStart => "Game Start",
            Self::Timer { .. } => "Timer",
            Self::Signal { .. } => "Signal",
            Self::TriggerEnter { .. } => "Trigger Enter",
            Self::TriggerExit { .. } => "Trigger Exit",
            Self::Interaction { .. } => "Interaction",
            Self::Sequence => "Sequence",
            Self::Branch => "Branch",
            Self::Parallel => "Parallel",
            Self::Wait { .. } => "Wait",
            Self::Once { .. } => "Once",
            Self::Gate { .. } => "Gate",
            Self::Reroute => "Reroute",
            Self::FlagEquals { .. } => "Flag Equals",
            Self::CounterAtLeast { .. } => "Counter At Least",
            Self::EntityVisible { .. } => "Entity Visible",
            Self::EntityEnabled { .. } => "Entity Enabled",
            Self::EntityHasTag { .. } => "Entity Has Tag",
            Self::ReferenceExists { .. } => "Reference Exists",
            Self::WorldAction(_) => "World Action",
            Self::HostEffect(_) => "Host Effect",
            Self::Comment { .. } => "Comment",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BehaviorNodeFamily {
    Event,
    Flow,
    Condition,
    Action,
    Organization,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum BehaviorDiagnosticSeverity {
    Info,
    Warning,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BehaviorDiagnostic {
    pub severity: BehaviorDiagnosticSeverity,
    pub code: &'static str,
    pub message: String,
    pub node_id: Option<String>,
    pub edge_id: Option<String>,
}

impl BehaviorDiagnostic {
    fn node(
        severity: BehaviorDiagnosticSeverity,
        code: &'static str,
        node_id: &str,
        message: impl Into<String>,
    ) -> Self {
        Self {
            severity,
            code,
            message: message.into(),
            node_id: Some(node_id.to_string()),
            edge_id: None,
        }
    }

    fn edge(
        severity: BehaviorDiagnosticSeverity,
        code: &'static str,
        edge_id: &str,
        message: impl Into<String>,
    ) -> Self {
        Self {
            severity,
            code,
            message: message.into(),
            node_id: None,
            edge_id: Some(edge_id.to_string()),
        }
    }

    fn asset(
        severity: BehaviorDiagnosticSeverity,
        code: &'static str,
        message: impl Into<String>,
    ) -> Self {
        Self {
            severity,
            code,
            message: message.into(),
            node_id: None,
            edge_id: None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BehaviorReferenceCatalog {
    pub entities: BTreeSet<String>,
    pub spawns: BTreeSet<String>,
    pub lights: BTreeSet<String>,
    pub triggers: BTreeSet<String>,
    pub interactions: BTreeSet<String>,
    pub transitions: BTreeSet<String>,
    pub sequences: BTreeSet<String>,
    pub camera_profiles: BTreeSet<String>,
    pub controller_profiles: BTreeSet<String>,
    pub assets: BTreeSet<String>,
    pub signals: BTreeSet<String>,
}

impl BehaviorReferenceCatalog {
    pub fn from_world(world: &World3D) -> Self {
        Self {
            entities: world
                .entities()
                .iter()
                .map(|value| value.id.clone())
                .collect(),
            spawns: world
                .spawns()
                .iter()
                .map(|value| value.id.clone())
                .collect(),
            lights: world
                .lights()
                .iter()
                .map(|value| value.id.clone())
                .collect(),
            triggers: world
                .triggers()
                .iter()
                .map(|value| value.id.clone())
                .collect(),
            interactions: world
                .interactables()
                .iter()
                .map(|value| value.id.clone())
                .collect(),
            transitions: world
                .transitions()
                .iter()
                .map(|value| value.id.clone())
                .collect(),
            sequences: world
                .sequences()
                .iter()
                .map(|value| value.id.clone())
                .collect(),
            camera_profiles: world
                .camera_profiles()
                .iter()
                .map(|value| value.id.clone())
                .collect(),
            controller_profiles: world
                .controller_profiles()
                .iter()
                .map(|value| value.id.clone())
                .collect(),
            ..Self::default()
        }
    }

    fn contains(&self, kind: BehaviorReferenceKind, id: &str) -> bool {
        match kind {
            BehaviorReferenceKind::Entity => self.entities.contains(id),
            BehaviorReferenceKind::Spawn => self.spawns.contains(id),
            BehaviorReferenceKind::Light => self.lights.contains(id),
            BehaviorReferenceKind::Trigger => self.triggers.contains(id),
            BehaviorReferenceKind::Interaction => self.interactions.contains(id),
            BehaviorReferenceKind::Transition => self.transitions.contains(id),
            BehaviorReferenceKind::Sequence => self.sequences.contains(id),
            BehaviorReferenceKind::CameraProfile => self.camera_profiles.contains(id),
            BehaviorReferenceKind::ControllerProfile => self.controller_profiles.contains(id),
            BehaviorReferenceKind::Asset => self.assets.contains(id),
            BehaviorReferenceKind::Signal => self.signals.contains(id),
        }
    }
}

#[derive(Clone, Debug)]
pub struct BehaviorProgram {
    asset: BehaviorAsset,
    node_index: HashMap<String, usize>,
    outgoing: HashMap<(String, String), Vec<usize>>,
    incoming: HashMap<(String, String), Vec<usize>>,
    diagnostics: Vec<BehaviorDiagnostic>,
}

/// Stateless compiler facade for callers that want optional world/project
/// reference validation without coupling compilation to file I/O.
#[derive(Clone, Debug, Default)]
pub struct BehaviorCompiler {
    references: Option<BehaviorReferenceCatalog>,
}

impl BehaviorCompiler {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_references(references: BehaviorReferenceCatalog) -> Self {
        Self {
            references: Some(references),
        }
    }

    pub fn references(&self) -> Option<&BehaviorReferenceCatalog> {
        self.references.as_ref()
    }

    pub fn compile(&self, asset: &BehaviorAsset) -> Result<BehaviorProgram, BehaviorCompileError> {
        compile_behavior(asset, self.references.as_ref())
    }
}

impl BehaviorProgram {
    pub fn asset(&self) -> &BehaviorAsset {
        &self.asset
    }

    pub fn diagnostics(&self) -> &[BehaviorDiagnostic] {
        &self.diagnostics
    }

    pub fn node(&self, id: &str) -> Option<&BehaviorNode> {
        self.node_index
            .get(id)
            .map(|index| &self.asset.nodes[*index])
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BehaviorCompileError {
    pub diagnostics: Vec<BehaviorDiagnostic>,
}

impl fmt::Display for BehaviorCompileError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(first) = self
            .diagnostics
            .iter()
            .find(|diagnostic| diagnostic.severity == BehaviorDiagnosticSeverity::Error)
        {
            write!(formatter, "behavior compile failed: {}", first.message)
        } else {
            formatter.write_str("behavior compile failed")
        }
    }
}

impl std::error::Error for BehaviorCompileError {}

impl BehaviorAsset {
    pub fn parse(source: &str) -> Result<BehaviorParseReport, BehaviorParseError> {
        parse_behavior(source)
    }

    pub fn serialize_v2(&self) -> Result<String, String> {
        serialize_behavior_v2(self)
    }

    pub fn compile(&self) -> Result<BehaviorProgram, BehaviorCompileError> {
        BehaviorCompiler::new().compile(self)
    }

    pub fn compile_with_references(
        &self,
        references: &BehaviorReferenceCatalog,
    ) -> Result<BehaviorProgram, BehaviorCompileError> {
        BehaviorCompiler::with_references(references.clone()).compile(self)
    }

    /// Returns compile diagnostics without discarding warnings when the graph
    /// is executable or errors when it is still being authored.
    pub fn diagnostics(&self) -> Vec<BehaviorDiagnostic> {
        match self.compile() {
            Ok(program) => program.diagnostics,
            Err(error) => error.diagnostics,
        }
    }

    pub fn diagnostics_with_references(
        &self,
        references: &BehaviorReferenceCatalog,
    ) -> Vec<BehaviorDiagnostic> {
        match self.compile_with_references(references) {
            Ok(program) => program.diagnostics,
            Err(error) => error.diagnostics,
        }
    }
}

fn compile_behavior(
    asset: &BehaviorAsset,
    references: Option<&BehaviorReferenceCatalog>,
) -> Result<BehaviorProgram, BehaviorCompileError> {
    let mut diagnostics = Vec::new();
    let mut node_index = HashMap::new();
    let mut edge_ids = HashSet::new();
    let mut outgoing: HashMap<(String, String), Vec<usize>> = HashMap::new();
    let mut incoming: HashMap<(String, String), Vec<usize>> = HashMap::new();

    if asset.version != BEHAVIOR_ASSET_VERSION {
        push_diagnostic(
            &mut diagnostics,
            BehaviorDiagnostic::asset(
                BehaviorDiagnosticSeverity::Error,
                "BHV001",
                format!(
                    "unsupported behavior version {}; expected {}",
                    asset.version, BEHAVIOR_ASSET_VERSION
                ),
            ),
        );
    }
    if let Err(message) = validate_identifier(&asset.id, "behavior id") {
        push_diagnostic(
            &mut diagnostics,
            BehaviorDiagnostic::asset(BehaviorDiagnosticSeverity::Error, "BHV002", message),
        );
    }
    if asset.nodes.len() > MAX_BEHAVIOR_NODES {
        push_diagnostic(
            &mut diagnostics,
            BehaviorDiagnostic::asset(
                BehaviorDiagnosticSeverity::Error,
                "BHV003",
                format!("behavior exceeds the {MAX_BEHAVIOR_NODES} node limit"),
            ),
        );
    }
    if asset.edges.len() > MAX_BEHAVIOR_EDGES {
        push_diagnostic(
            &mut diagnostics,
            BehaviorDiagnostic::asset(
                BehaviorDiagnosticSeverity::Error,
                "BHV004",
                format!("behavior exceeds the {MAX_BEHAVIOR_EDGES} edge limit"),
            ),
        );
    }

    for (index, node) in asset.nodes.iter().enumerate() {
        if node_index.insert(node.id.clone(), index).is_some() {
            push_diagnostic(
                &mut diagnostics,
                BehaviorDiagnostic::node(
                    BehaviorDiagnosticSeverity::Error,
                    "BHV010",
                    &node.id,
                    format!("node id '{}' is duplicated", node.id),
                ),
            );
        }
        if let Err(message) = validate_identifier(&node.id, "node id") {
            push_diagnostic(
                &mut diagnostics,
                BehaviorDiagnostic::node(
                    BehaviorDiagnosticSeverity::Error,
                    "BHV011",
                    &node.id,
                    message,
                ),
            );
        }
        if !node.position[0].is_finite() || !node.position[1].is_finite() {
            push_diagnostic(
                &mut diagnostics,
                BehaviorDiagnostic::node(
                    BehaviorDiagnosticSeverity::Error,
                    "BHV012",
                    &node.id,
                    "node position must contain finite numbers",
                ),
            );
        }
        validate_node_payload(node, references, &mut diagnostics);
    }

    for (edge_index, edge) in asset.edges.iter().enumerate() {
        if !edge_ids.insert(edge.id.clone()) {
            push_diagnostic(
                &mut diagnostics,
                BehaviorDiagnostic::edge(
                    BehaviorDiagnosticSeverity::Error,
                    "BHV020",
                    &edge.id,
                    format!("edge id '{}' is duplicated", edge.id),
                ),
            );
        }
        let Some(from_index) = node_index.get(&edge.from_node).copied() else {
            push_diagnostic(
                &mut diagnostics,
                BehaviorDiagnostic::edge(
                    BehaviorDiagnosticSeverity::Error,
                    "BHV021",
                    &edge.id,
                    format!("edge references missing source node '{}'", edge.from_node),
                ),
            );
            continue;
        };
        let Some(to_index) = node_index.get(&edge.to_node).copied() else {
            push_diagnostic(
                &mut diagnostics,
                BehaviorDiagnostic::edge(
                    BehaviorDiagnosticSeverity::Error,
                    "BHV022",
                    &edge.id,
                    format!("edge references missing target node '{}'", edge.to_node),
                ),
            );
            continue;
        };
        let from_port = asset.nodes[from_index]
            .kind
            .ports()
            .into_iter()
            .find(|port| port.id == edge.from_port);
        let to_port = asset.nodes[to_index]
            .kind
            .ports()
            .into_iter()
            .find(|port| port.id == edge.to_port);
        let Some(from_port) = from_port else {
            push_diagnostic(
                &mut diagnostics,
                BehaviorDiagnostic::edge(
                    BehaviorDiagnosticSeverity::Error,
                    "BHV023",
                    &edge.id,
                    format!(
                        "source node '{}' has no '{}' port",
                        edge.from_node, edge.from_port
                    ),
                ),
            );
            continue;
        };
        let Some(to_port) = to_port else {
            push_diagnostic(
                &mut diagnostics,
                BehaviorDiagnostic::edge(
                    BehaviorDiagnosticSeverity::Error,
                    "BHV024",
                    &edge.id,
                    format!(
                        "target node '{}' has no '{}' port",
                        edge.to_node, edge.to_port
                    ),
                ),
            );
            continue;
        };
        if from_port.direction != BehaviorPortDirection::Output
            || to_port.direction != BehaviorPortDirection::Input
        {
            push_diagnostic(
                &mut diagnostics,
                BehaviorDiagnostic::edge(
                    BehaviorDiagnosticSeverity::Error,
                    "BHV025",
                    &edge.id,
                    "edges must connect an output port to an input port",
                ),
            );
            continue;
        }
        if from_port.value_type != to_port.value_type {
            push_diagnostic(
                &mut diagnostics,
                BehaviorDiagnostic::edge(
                    BehaviorDiagnosticSeverity::Error,
                    "BHV026",
                    &edge.id,
                    format!(
                        "port type mismatch: {:?} cannot connect to {:?}",
                        from_port.value_type, to_port.value_type
                    ),
                ),
            );
            continue;
        }
        outgoing
            .entry((edge.from_node.clone(), edge.from_port.clone()))
            .or_default()
            .push(edge_index);
        incoming
            .entry((edge.to_node.clone(), edge.to_port.clone()))
            .or_default()
            .push(edge_index);
    }

    for edges in outgoing.values_mut() {
        edges.sort_by(|left, right| asset.edges[*left].id.cmp(&asset.edges[*right].id));
    }
    for edges in incoming.values_mut() {
        edges.sort_by(|left, right| asset.edges[*left].id.cmp(&asset.edges[*right].id));
    }

    for node in &asset.nodes {
        for port in node.kind.ports() {
            let connections = match port.direction {
                BehaviorPortDirection::Input => incoming.get(&(node.id.clone(), port.id.into())),
                BehaviorPortDirection::Output => outgoing.get(&(node.id.clone(), port.id.into())),
            }
            .map_or(0, Vec::len);
            if port.required && connections == 0 {
                push_diagnostic(
                    &mut diagnostics,
                    BehaviorDiagnostic::node(
                        BehaviorDiagnosticSeverity::Error,
                        "BHV027",
                        &node.id,
                        format!("required port '{}' is not connected", port.id),
                    ),
                );
            }
            if !port.multiple && connections > 1 {
                push_diagnostic(
                    &mut diagnostics,
                    BehaviorDiagnostic::node(
                        BehaviorDiagnosticSeverity::Error,
                        "BHV028",
                        &node.id,
                        format!("port '{}' accepts one connection", port.id),
                    ),
                );
            }
        }
    }

    validate_groups(asset, &node_index, &mut diagnostics);
    validate_flow_cycles(asset, &node_index, &outgoing, &mut diagnostics);
    validate_reachability(asset, &node_index, &outgoing, &mut diagnostics);

    if !asset
        .nodes
        .iter()
        .any(|node| node.kind.family() == BehaviorNodeFamily::Event)
    {
        push_diagnostic(
            &mut diagnostics,
            BehaviorDiagnostic::asset(
                BehaviorDiagnosticSeverity::Error,
                "BHV040",
                "behavior needs at least one event node",
            ),
        );
    }

    if diagnostics
        .iter()
        .any(|diagnostic| diagnostic.severity == BehaviorDiagnosticSeverity::Error)
    {
        return Err(BehaviorCompileError { diagnostics });
    }
    Ok(BehaviorProgram {
        asset: asset.clone(),
        node_index,
        outgoing,
        incoming,
        diagnostics,
    })
}

fn validate_node_payload(
    node: &BehaviorNode,
    references: Option<&BehaviorReferenceCatalog>,
    diagnostics: &mut Vec<BehaviorDiagnostic>,
) {
    let invalid_identifier = match &node.kind {
        BehaviorNodeKind::Signal { signal } => Some((signal.as_str(), "signal")),
        BehaviorNodeKind::TriggerEnter { trigger } | BehaviorNodeKind::TriggerExit { trigger } => {
            Some((trigger.as_str(), "trigger"))
        }
        BehaviorNodeKind::Interaction { target } => Some((target.as_str(), "interaction")),
        BehaviorNodeKind::Once { key }
        | BehaviorNodeKind::Gate { key, .. }
        | BehaviorNodeKind::FlagEquals { key, .. }
        | BehaviorNodeKind::CounterAtLeast { key, .. } => Some((key.as_str(), "state key")),
        BehaviorNodeKind::EntityVisible { id, .. } | BehaviorNodeKind::EntityEnabled { id, .. } => {
            Some((id.as_str(), "entity"))
        }
        BehaviorNodeKind::EntityHasTag { id, .. }
        | BehaviorNodeKind::ReferenceExists { id, .. } => Some((id.as_str(), "reference")),
        BehaviorNodeKind::HostEffect(effect) => Some((host_effect_id(effect), "host effect id")),
        BehaviorNodeKind::WorldAction(command) => command_primary_identifier(command),
        _ => None,
    };
    if let Some((value, label)) = invalid_identifier
        && let Err(message) = validate_identifier(value, label)
    {
        push_diagnostic(
            diagnostics,
            BehaviorDiagnostic::node(
                BehaviorDiagnosticSeverity::Error,
                "BHV013",
                &node.id,
                message,
            ),
        );
    }
    match &node.kind {
        BehaviorNodeKind::Timer { seconds } | BehaviorNodeKind::Wait { seconds }
            if !seconds.is_finite() || *seconds <= 0.0 =>
        {
            push_diagnostic(
                diagnostics,
                BehaviorDiagnostic::node(
                    BehaviorDiagnosticSeverity::Error,
                    "BHV014",
                    &node.id,
                    "duration must be a positive finite number",
                ),
            );
        }
        BehaviorNodeKind::EntityHasTag { tag, .. } => {
            if let Err(message) = validate_identifier(tag, "tag") {
                push_diagnostic(
                    diagnostics,
                    BehaviorDiagnostic::node(
                        BehaviorDiagnosticSeverity::Error,
                        "BHV015",
                        &node.id,
                        message,
                    ),
                );
            }
        }
        BehaviorNodeKind::WorldAction(command) => {
            if let Err(message) = validate_world_command(command) {
                push_diagnostic(
                    diagnostics,
                    BehaviorDiagnostic::node(
                        BehaviorDiagnosticSeverity::Error,
                        "BHV016",
                        &node.id,
                        message,
                    ),
                );
            }
        }
        _ => {}
    }
    if let Some(references) = references {
        for (kind, id) in node_references(&node.kind) {
            if !references.contains(kind, id) {
                push_diagnostic(
                    diagnostics,
                    BehaviorDiagnostic::node(
                        BehaviorDiagnosticSeverity::Error,
                        "BHV050",
                        &node.id,
                        format!("missing {:?} reference '{id}'", kind),
                    ),
                );
            }
        }
    }
}

fn validate_groups(
    asset: &BehaviorAsset,
    node_index: &HashMap<String, usize>,
    diagnostics: &mut Vec<BehaviorDiagnostic>,
) {
    if asset.groups.len() > MAX_BEHAVIOR_GROUPS {
        push_diagnostic(
            diagnostics,
            BehaviorDiagnostic::asset(
                BehaviorDiagnosticSeverity::Error,
                "BHV060",
                format!("behavior exceeds the {MAX_BEHAVIOR_GROUPS} group limit"),
            ),
        );
    }
    let mut ids = HashSet::new();
    for group in &asset.groups {
        if !ids.insert(group.id.as_str()) {
            push_diagnostic(
                diagnostics,
                BehaviorDiagnostic::asset(
                    BehaviorDiagnosticSeverity::Error,
                    "BHV061",
                    format!("group id '{}' is duplicated", group.id),
                ),
            );
        }
        for node_id in &group.node_ids {
            if !node_index.contains_key(node_id) {
                push_diagnostic(
                    diagnostics,
                    BehaviorDiagnostic::asset(
                        BehaviorDiagnosticSeverity::Error,
                        "BHV062",
                        format!("group '{}' references missing node '{node_id}'", group.id),
                    ),
                );
            }
        }
    }
}

fn validate_flow_cycles(
    asset: &BehaviorAsset,
    node_index: &HashMap<String, usize>,
    outgoing: &HashMap<(String, String), Vec<usize>>,
    diagnostics: &mut Vec<BehaviorDiagnostic>,
) {
    fn visit(
        index: usize,
        asset: &BehaviorAsset,
        node_index: &HashMap<String, usize>,
        outgoing: &HashMap<(String, String), Vec<usize>>,
        colors: &mut [u8],
    ) -> Option<String> {
        colors[index] = 1;
        let node = &asset.nodes[index];
        for port in node.kind.ports().into_iter().filter(|port| {
            port.direction == BehaviorPortDirection::Output
                && port.value_type == BehaviorPortType::Flow
        }) {
            let Some(edges) = outgoing.get(&(node.id.clone(), port.id.into())) else {
                continue;
            };
            for edge_index in edges {
                let edge = &asset.edges[*edge_index];
                let Some(target) = node_index.get(&edge.to_node).copied() else {
                    continue;
                };
                if colors[target] == 1 {
                    return Some(edge.id.clone());
                }
                if colors[target] == 0
                    && let Some(edge_id) = visit(target, asset, node_index, outgoing, colors)
                {
                    return Some(edge_id);
                }
            }
        }
        colors[index] = 2;
        None
    }

    let mut colors = vec![0; asset.nodes.len()];
    for index in 0..asset.nodes.len() {
        if colors[index] == 0
            && let Some(edge_id) = visit(index, asset, node_index, outgoing, &mut colors)
        {
            push_diagnostic(
                diagnostics,
                BehaviorDiagnostic::edge(
                    BehaviorDiagnosticSeverity::Error,
                    "BHV030",
                    &edge_id,
                    "unbounded flow cycle is not allowed",
                ),
            );
            return;
        }
    }
}

fn validate_reachability(
    asset: &BehaviorAsset,
    node_index: &HashMap<String, usize>,
    outgoing: &HashMap<(String, String), Vec<usize>>,
    diagnostics: &mut Vec<BehaviorDiagnostic>,
) {
    let mut reachable = HashSet::new();
    let mut pending: Vec<usize> = asset
        .nodes
        .iter()
        .enumerate()
        .filter_map(|(index, node)| {
            (node.kind.family() == BehaviorNodeFamily::Event).then_some(index)
        })
        .collect();
    while let Some(index) = pending.pop() {
        if !reachable.insert(index) {
            continue;
        }
        let node = &asset.nodes[index];
        for port in node.kind.ports().into_iter().filter(|port| {
            port.direction == BehaviorPortDirection::Output
                && port.value_type == BehaviorPortType::Flow
        }) {
            if let Some(edges) = outgoing.get(&(node.id.clone(), port.id.into())) {
                pending.extend(edges.iter().filter_map(|edge_index| {
                    node_index.get(&asset.edges[*edge_index].to_node).copied()
                }));
            }
        }
    }
    for (index, node) in asset.nodes.iter().enumerate() {
        if !reachable.contains(&index)
            && node.kind.family() != BehaviorNodeFamily::Organization
            && !matches!(node.kind.family(), BehaviorNodeFamily::Condition)
        {
            push_diagnostic(
                diagnostics,
                BehaviorDiagnostic::node(
                    BehaviorDiagnosticSeverity::Warning,
                    "BHV041",
                    &node.id,
                    "node is not reachable from an event",
                ),
            );
        }
    }
}

fn push_diagnostic(diagnostics: &mut Vec<BehaviorDiagnostic>, diagnostic: BehaviorDiagnostic) {
    if diagnostics.len() < MAX_BEHAVIOR_DIAGNOSTICS {
        diagnostics.push(diagnostic);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BehaviorEvent {
    GameStart,
    Signal(String),
    TriggerEnter(String),
    TriggerExit(String),
    Interaction(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BehaviorTracePhase {
    Enter,
    Condition,
    Wait,
    Effect,
    Exit,
    Breakpoint,
    Error,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BehaviorTraceEvent {
    pub behavior_id: String,
    pub node_id: String,
    pub phase: BehaviorTracePhase,
    pub tick: u64,
    pub time_seconds: f64,
    pub inputs: Vec<(String, String)>,
    pub outputs: Vec<(String, String)>,
    pub state_reads: Vec<(String, String)>,
    pub state_writes: Vec<(String, String)>,
    pub effect: Option<String>,
    pub error: Option<String>,
}

impl BehaviorTraceEvent {
    fn new(
        behavior_id: &str,
        node_id: &str,
        phase: BehaviorTracePhase,
        tick: u64,
        time_seconds: f64,
    ) -> Self {
        Self {
            behavior_id: behavior_id.to_string(),
            node_id: node_id.to_string(),
            phase,
            tick,
            time_seconds,
            inputs: Vec::new(),
            outputs: Vec::new(),
            state_reads: Vec::new(),
            state_writes: Vec::new(),
            effect: None,
            error: None,
        }
    }
}

pub trait BehaviorHost {
    fn handle_behavior_effect(
        &mut self,
        behavior_id: &str,
        node_id: &str,
        effect: &BehaviorHostEffect,
    ) -> Result<(), String>;
}

#[derive(Default)]
pub struct NoopBehaviorHost;

impl BehaviorHost for NoopBehaviorHost {
    fn handle_behavior_effect(
        &mut self,
        _behavior_id: &str,
        _node_id: &str,
        _effect: &BehaviorHostEffect,
    ) -> Result<(), String> {
        Ok(())
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct BehaviorStepReport {
    pub executed_nodes: Vec<String>,
    pub world_commands: Vec<WorldCommand>,
    pub host_effects: Vec<BehaviorHostEffect>,
    pub trace: Vec<BehaviorTraceEvent>,
    pub errors: Vec<String>,
    pub budget_exhausted: bool,
    pub paused: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct ScheduledNode {
    ready_at: f64,
    order: u64,
    node_id: String,
    input_port: String,
}

#[derive(Clone, Debug)]
pub struct BehaviorRuntime {
    program: BehaviorProgram,
    time_seconds: f64,
    tick: u64,
    next_order: u64,
    queue: Vec<ScheduledNode>,
    timer_deadlines: BTreeMap<String, f64>,
    once_nodes: HashSet<String>,
    breakpoints: HashSet<String>,
    paused: bool,
    current_node: Option<String>,
    skip_breakpoint_once: Option<String>,
    step_remaining: Option<usize>,
    break_on_error: bool,
    step_budget: usize,
    recent_trace: Vec<BehaviorTraceEvent>,
    recent_trace_limit: usize,
}

impl BehaviorRuntime {
    pub fn new(program: BehaviorProgram) -> Self {
        let timer_deadlines = program
            .asset
            .nodes
            .iter()
            .filter_map(|node| match node.kind {
                BehaviorNodeKind::Timer { seconds } => Some((node.id.clone(), f64::from(seconds))),
                _ => None,
            })
            .collect();
        Self {
            program,
            time_seconds: 0.0,
            tick: 0,
            next_order: 0,
            queue: Vec::new(),
            timer_deadlines,
            once_nodes: HashSet::new(),
            breakpoints: HashSet::new(),
            paused: false,
            current_node: None,
            skip_breakpoint_once: None,
            step_remaining: None,
            break_on_error: false,
            step_budget: DEFAULT_BEHAVIOR_STEP_BUDGET,
            recent_trace: Vec::new(),
            recent_trace_limit: 4096,
        }
    }

    pub fn program(&self) -> &BehaviorProgram {
        &self.program
    }

    pub fn time_seconds(&self) -> f64 {
        self.time_seconds
    }

    pub fn tick(&self) -> u64 {
        self.tick
    }

    pub fn current_node(&self) -> Option<&str> {
        self.current_node.as_deref()
    }

    pub fn is_paused(&self) -> bool {
        self.paused
    }

    pub fn pending_count(&self) -> usize {
        self.queue.len()
    }

    pub fn recent_trace(&self) -> &[BehaviorTraceEvent] {
        &self.recent_trace
    }

    pub fn clear_trace(&mut self) {
        self.recent_trace.clear();
    }

    pub fn set_step_budget(&mut self, budget: usize) {
        self.step_budget = budget.max(1);
    }

    pub fn set_trace_limit(&mut self, limit: usize) {
        self.recent_trace_limit = limit;
        trim_trace(&mut self.recent_trace, limit);
    }

    pub fn set_break_on_error(&mut self, enabled: bool) {
        self.break_on_error = enabled;
    }

    pub fn set_breakpoint(&mut self, node_id: impl Into<String>, enabled: bool) -> bool {
        let node_id = node_id.into();
        if self.program.node(&node_id).is_none() {
            return false;
        }
        if enabled {
            self.breakpoints.insert(node_id);
        } else {
            self.breakpoints.remove(&node_id);
        }
        true
    }

    pub fn pause(&mut self) {
        self.paused = true;
        self.step_remaining = None;
    }

    pub fn continue_execution(&mut self) {
        self.skip_breakpoint_once.clone_from(&self.current_node);
        self.paused = false;
        self.step_remaining = None;
    }

    pub fn step_once(&mut self) {
        self.skip_breakpoint_once.clone_from(&self.current_node);
        self.paused = false;
        self.step_remaining = Some(1);
    }

    pub fn reset(&mut self) {
        self.time_seconds = 0.0;
        self.tick = 0;
        self.next_order = 0;
        self.queue.clear();
        self.once_nodes.clear();
        self.paused = false;
        self.current_node = None;
        self.skip_breakpoint_once = None;
        self.step_remaining = None;
        self.recent_trace.clear();
        self.timer_deadlines = self
            .program
            .asset
            .nodes
            .iter()
            .filter_map(|node| match node.kind {
                BehaviorNodeKind::Timer { seconds } => Some((node.id.clone(), f64::from(seconds))),
                _ => None,
            })
            .collect();
    }

    pub fn dispatch(&mut self, event: &BehaviorEvent) -> usize {
        let matching: Vec<String> = self
            .program
            .asset
            .nodes
            .iter()
            .filter(|node| event_matches(&node.kind, event))
            .map(|node| node.id.clone())
            .collect();
        for node_id in &matching {
            self.schedule(node_id, "event", self.time_seconds);
        }
        matching.len()
    }

    pub fn advance(
        &mut self,
        dt: f32,
        world: &mut WorldRuntime,
        host: &mut impl BehaviorHost,
    ) -> BehaviorStepReport {
        let mut report = BehaviorStepReport::default();
        if !dt.is_finite() || dt < 0.0 {
            report
                .errors
                .push("behavior timestep must be a non-negative finite number".to_string());
            return report;
        }
        self.tick = self.tick.saturating_add(1);
        self.time_seconds += f64::from(dt);
        self.schedule_elapsed_timers(&mut report);
        if self.paused {
            report.paused = true;
            return report;
        }

        let mut executed = 0;
        while executed < self.step_budget {
            let Some(queue_index) = self.next_ready_index() else {
                break;
            };
            let scheduled = self.queue.remove(queue_index);
            self.current_node = Some(scheduled.node_id.clone());
            if self.breakpoints.contains(&scheduled.node_id)
                && self.skip_breakpoint_once.as_deref() != Some(&scheduled.node_id)
            {
                self.queue.push(scheduled.clone());
                self.paused = true;
                let mut trace = self.trace_for(&scheduled.node_id, BehaviorTracePhase::Breakpoint);
                trace
                    .inputs
                    .push(("flow".to_string(), scheduled.input_port));
                self.record_trace(trace, &mut report);
                break;
            }
            if self.skip_breakpoint_once.as_deref() == Some(&scheduled.node_id) {
                self.skip_breakpoint_once = None;
            }
            executed += 1;
            report.executed_nodes.push(scheduled.node_id.clone());
            self.execute_scheduled(&scheduled, world, host, &mut report);
            if let Some(remaining) = &mut self.step_remaining {
                *remaining = remaining.saturating_sub(1);
                if *remaining == 0 {
                    self.step_remaining = None;
                    self.paused = true;
                    break;
                }
            }
            if self.paused {
                break;
            }
        }
        if executed == self.step_budget && self.next_ready_index().is_some() {
            report.budget_exhausted = true;
        }
        report.paused = self.paused;
        report
    }

    fn schedule_elapsed_timers(&mut self, report: &mut BehaviorStepReport) {
        let mut due = Vec::new();
        for (node_id, deadline) in &self.timer_deadlines {
            if *deadline <= self.time_seconds {
                due.push(node_id.clone());
            }
        }
        for node_id in due.into_iter().take(self.step_budget) {
            let Some(BehaviorNode {
                kind: BehaviorNodeKind::Timer { seconds },
                ..
            }) = self.program.node(&node_id)
            else {
                continue;
            };
            let interval = f64::from(*seconds);
            let mut deadline = *self.timer_deadlines.get(&node_id).unwrap_or(&interval);
            self.schedule(&node_id, "timer", deadline);
            while deadline <= self.time_seconds {
                deadline += interval;
            }
            self.timer_deadlines.insert(node_id, deadline);
        }
        if self
            .timer_deadlines
            .values()
            .filter(|deadline| **deadline <= self.time_seconds)
            .count()
            > self.step_budget
        {
            report
                .errors
                .push("timer activation budget exhausted".to_string());
        }
    }

    fn next_ready_index(&self) -> Option<usize> {
        self.queue
            .iter()
            .enumerate()
            .filter(|(_, scheduled)| scheduled.ready_at <= self.time_seconds)
            .min_by(|(_, left), (_, right)| {
                left.ready_at
                    .total_cmp(&right.ready_at)
                    .then_with(|| left.order.cmp(&right.order))
            })
            .map(|(index, _)| index)
    }

    fn schedule(&mut self, node_id: &str, input_port: &str, ready_at: f64) {
        let order = self.next_order;
        self.next_order = self.next_order.saturating_add(1);
        self.queue.push(ScheduledNode {
            ready_at,
            order,
            node_id: node_id.to_string(),
            input_port: input_port.to_string(),
        });
    }

    fn execute_scheduled(
        &mut self,
        scheduled: &ScheduledNode,
        world: &mut WorldRuntime,
        host: &mut impl BehaviorHost,
        report: &mut BehaviorStepReport,
    ) {
        let Some(node) = self.program.node(&scheduled.node_id).cloned() else {
            self.record_error(
                &scheduled.node_id,
                "scheduled node no longer exists",
                report,
            );
            return;
        };
        let mut enter = self.trace_for(&node.id, BehaviorTracePhase::Enter);
        enter
            .inputs
            .push(("flow".to_string(), scheduled.input_port.clone()));
        self.record_trace(enter, report);

        let mut output_ports: Vec<&str> = Vec::new();
        let mut delay = 0.0;
        let result = match &node.kind {
            BehaviorNodeKind::GameStart
            | BehaviorNodeKind::Timer { .. }
            | BehaviorNodeKind::Signal { .. }
            | BehaviorNodeKind::TriggerEnter { .. }
            | BehaviorNodeKind::TriggerExit { .. }
            | BehaviorNodeKind::Interaction { .. }
            | BehaviorNodeKind::Sequence
            | BehaviorNodeKind::Parallel
            | BehaviorNodeKind::Reroute => {
                output_ports.push("out");
                Ok(())
            }
            BehaviorNodeKind::Branch => match self.branch_value(&node.id, world) {
                Ok((value, reads)) => {
                    output_ports.push(if value { "true" } else { "false" });
                    let mut trace = self.trace_for(&node.id, BehaviorTracePhase::Condition);
                    trace.state_reads = reads;
                    trace
                        .outputs
                        .push(("condition".to_string(), value.to_string()));
                    self.record_trace(trace, report);
                    Ok(())
                }
                Err(message) => Err(message),
            },
            BehaviorNodeKind::Wait { seconds } => {
                delay = f64::from(*seconds);
                output_ports.push("out");
                let mut trace = self.trace_for(&node.id, BehaviorTracePhase::Wait);
                trace
                    .outputs
                    .push(("delay".to_string(), format_number(*seconds)));
                self.record_trace(trace, report);
                Ok(())
            }
            BehaviorNodeKind::Once { .. } => {
                if self.once_nodes.insert(node.id.clone()) {
                    output_ports.push("out");
                }
                Ok(())
            }
            BehaviorNodeKind::Gate { key, open_when } => {
                let actual = world.state().flag(key);
                let mut trace = self.trace_for(&node.id, BehaviorTracePhase::Condition);
                trace.state_reads.push((key.clone(), actual.to_string()));
                trace
                    .outputs
                    .push(("open".to_string(), (actual == *open_when).to_string()));
                self.record_trace(trace, report);
                if actual == *open_when {
                    output_ports.push("out");
                }
                Ok(())
            }
            kind @ (BehaviorNodeKind::FlagEquals { .. }
            | BehaviorNodeKind::CounterAtLeast { .. }
            | BehaviorNodeKind::EntityVisible { .. }
            | BehaviorNodeKind::EntityEnabled { .. }
            | BehaviorNodeKind::EntityHasTag { .. }
            | BehaviorNodeKind::ReferenceExists { .. }) => match evaluate_condition(kind, world) {
                Ok((value, reads)) => {
                    output_ports.push(if value { "true" } else { "false" });
                    let mut trace = self.trace_for(&node.id, BehaviorTracePhase::Condition);
                    trace.state_reads = reads;
                    trace.outputs.push(("value".to_string(), value.to_string()));
                    self.record_trace(trace, report);
                    Ok(())
                }
                Err(message) => Err(message),
            },
            BehaviorNodeKind::WorldAction(command) => {
                let command = command.clone();
                match world.apply_command(&command) {
                    Ok(_) => {
                        report.world_commands.push(command.clone());
                        let mut trace = self.trace_for(&node.id, BehaviorTracePhase::Effect);
                        trace.effect = Some(format!("{command:?}"));
                        trace.state_writes = command_state_writes(&command, world);
                        self.record_trace(trace, report);
                        output_ports.push("out");
                        Ok(())
                    }
                    Err(message) => Err(message),
                }
            }
            BehaviorNodeKind::HostEffect(effect) => {
                match host.handle_behavior_effect(&self.program.asset.id, &node.id, effect) {
                    Ok(()) => {
                        report.host_effects.push(effect.clone());
                        let mut trace = self.trace_for(&node.id, BehaviorTracePhase::Effect);
                        trace.effect = Some(format!("{effect:?}"));
                        self.record_trace(trace, report);
                        output_ports.push("out");
                        Ok(())
                    }
                    Err(message) => Err(message),
                }
            }
            BehaviorNodeKind::Comment { .. } => Ok(()),
        };
        if let Err(message) = result {
            self.record_error(&node.id, &message, report);
            return;
        }
        for port in &output_ports {
            self.schedule_output(&node.id, port, self.time_seconds + delay);
        }
        let mut exit = self.trace_for(&node.id, BehaviorTracePhase::Exit);
        exit.outputs = output_ports
            .into_iter()
            .map(|port| ("flow".to_string(), port.to_string()))
            .collect();
        self.record_trace(exit, report);
    }

    fn branch_value(
        &self,
        node_id: &str,
        world: &WorldRuntime,
    ) -> Result<(bool, Vec<(String, String)>), String> {
        let edges = self
            .program
            .incoming
            .get(&(node_id.to_string(), "condition".to_string()))
            .ok_or_else(|| "branch condition is not connected".to_string())?;
        let edge = &self.program.asset.edges[edges[0]];
        let node = self
            .program
            .node(&edge.from_node)
            .ok_or_else(|| "branch condition node does not exist".to_string())?;
        evaluate_condition(&node.kind, world)
    }

    fn schedule_output(&mut self, node_id: &str, port: &str, ready_at: f64) {
        let Some(edges) = self
            .program
            .outgoing
            .get(&(node_id.to_string(), port.to_string()))
            .cloned()
        else {
            return;
        };
        for edge_index in edges {
            let edge = self.program.asset.edges[edge_index].clone();
            self.schedule(&edge.to_node, &edge.to_port, ready_at);
        }
    }

    fn record_error(&mut self, node_id: &str, message: &str, report: &mut BehaviorStepReport) {
        let message = format!("behavior node '{node_id}': {message}");
        report.errors.push(message.clone());
        let mut trace = self.trace_for(node_id, BehaviorTracePhase::Error);
        trace.error = Some(message);
        self.record_trace(trace, report);
        if self.break_on_error {
            self.paused = true;
        }
    }

    fn trace_for(&self, node_id: &str, phase: BehaviorTracePhase) -> BehaviorTraceEvent {
        BehaviorTraceEvent::new(
            &self.program.asset.id,
            node_id,
            phase,
            self.tick,
            self.time_seconds,
        )
    }

    fn record_trace(&mut self, trace: BehaviorTraceEvent, report: &mut BehaviorStepReport) {
        report.trace.push(trace.clone());
        if self.recent_trace_limit > 0 {
            self.recent_trace.push(trace);
            trim_trace(&mut self.recent_trace, self.recent_trace_limit);
        }
    }
}

fn trim_trace(trace: &mut Vec<BehaviorTraceEvent>, limit: usize) {
    let overflow = trace.len().saturating_sub(limit);
    if overflow > 0 {
        trace.drain(0..overflow);
    }
}

fn event_matches(kind: &BehaviorNodeKind, event: &BehaviorEvent) -> bool {
    match (kind, event) {
        (BehaviorNodeKind::GameStart, BehaviorEvent::GameStart) => true,
        (BehaviorNodeKind::Signal { signal: left }, BehaviorEvent::Signal(right)) => left == right,
        (BehaviorNodeKind::TriggerEnter { trigger: left }, BehaviorEvent::TriggerEnter(right))
        | (BehaviorNodeKind::TriggerExit { trigger: left }, BehaviorEvent::TriggerExit(right)) => {
            left == right
        }
        (BehaviorNodeKind::Interaction { target: left }, BehaviorEvent::Interaction(right)) => {
            left == right
        }
        _ => false,
    }
}

fn evaluate_condition(
    kind: &BehaviorNodeKind,
    world: &WorldRuntime,
) -> Result<(bool, Vec<(String, String)>), String> {
    match kind {
        BehaviorNodeKind::FlagEquals { key, value } => {
            let actual = world.state().flag(key);
            Ok((actual == *value, vec![(key.clone(), actual.to_string())]))
        }
        BehaviorNodeKind::CounterAtLeast { key, value } => {
            let actual = world.state().counter(key);
            Ok((actual >= *value, vec![(key.clone(), actual.to_string())]))
        }
        BehaviorNodeKind::EntityVisible { id, value } => {
            let actual = world.entity_visible(id);
            Ok((actual == *value, vec![(id.clone(), actual.to_string())]))
        }
        BehaviorNodeKind::EntityEnabled { id, value } => {
            let actual = world.entity_enabled(id);
            Ok((actual == *value, vec![(id.clone(), actual.to_string())]))
        }
        BehaviorNodeKind::EntityHasTag { id, tag } => {
            let entity = world
                .entity(id)
                .ok_or_else(|| format!("world entity '{id}' does not exist"))?;
            let value = entity.tags.iter().any(|candidate| candidate == tag);
            Ok((value, vec![(format!("{id}.tag"), tag.clone())]))
        }
        BehaviorNodeKind::ReferenceExists { kind, id } => {
            let value = runtime_reference_exists(world, *kind, id);
            Ok((value, vec![(format!("{kind:?}"), id.clone())]))
        }
        _ => Err("node does not produce a boolean condition".to_string()),
    }
}

fn runtime_reference_exists(world: &WorldRuntime, kind: BehaviorReferenceKind, id: &str) -> bool {
    let world_asset = world.world();
    match kind {
        BehaviorReferenceKind::Entity => world_asset.entity(id).is_some(),
        BehaviorReferenceKind::Spawn => world_asset.spawn(id).is_some(),
        BehaviorReferenceKind::Light => world_asset.light(id).is_some(),
        BehaviorReferenceKind::Trigger => world_asset.trigger(id).is_some(),
        BehaviorReferenceKind::Interaction => world_asset.interactable(id).is_some(),
        BehaviorReferenceKind::Transition => world_asset.transition(id).is_some(),
        BehaviorReferenceKind::Sequence => world_asset.sequence(id).is_some(),
        BehaviorReferenceKind::CameraProfile => world_asset.camera_profile(id).is_some(),
        BehaviorReferenceKind::ControllerProfile => world_asset.controller_profile(id).is_some(),
        BehaviorReferenceKind::Asset | BehaviorReferenceKind::Signal => false,
    }
}

fn command_state_writes(command: &WorldCommand, world: &WorldRuntime) -> Vec<(String, String)> {
    match command {
        WorldCommand::SetFlag { key, .. } | WorldCommand::ToggleFlag { key } => {
            vec![(key.clone(), world.state().flag(key).to_string())]
        }
        WorldCommand::SetCounter { key, .. } | WorldCommand::AddCounter { key, .. } => {
            vec![(key.clone(), world.state().counter(key).to_string())]
        }
        _ => Vec::new(),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BehaviorParseError {
    pub line: Option<usize>,
    pub message: String,
}

impl fmt::Display for BehaviorParseError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(line) = self.line {
            write!(formatter, "behavior line {line}: {}", self.message)
        } else {
            formatter.write_str(&self.message)
        }
    }
}

impl std::error::Error for BehaviorParseError {}

fn parse_error(line: Option<usize>, message: impl Into<String>) -> BehaviorParseError {
    BehaviorParseError {
        line,
        message: message.into(),
    }
}

pub fn parse_behavior(source: &str) -> Result<BehaviorParseReport, BehaviorParseError> {
    if source.len() > MAX_BEHAVIOR_SOURCE_BYTES {
        return Err(parse_error(
            None,
            format!(
                "behavior source exceeds the {} byte limit",
                MAX_BEHAVIOR_SOURCE_BYTES
            ),
        ));
    }
    let Some((line, header)) = source.lines().enumerate().find_map(|(index, line)| {
        let line = line.trim();
        (!line.is_empty() && !line.starts_with('#')).then_some((index + 1, line))
    }) else {
        return Err(parse_error(None, "behavior is empty"));
    };
    match header {
        BEHAVIOR_V1_HEADER => parse_behavior_v1(source),
        BEHAVIOR_V2_HEADER => parse_behavior_v2(source),
        _ => Err(parse_error(
            Some(line),
            format!(
                "unsupported header '{header}'; expected '{BEHAVIOR_V1_HEADER}' or '{BEHAVIOR_V2_HEADER}'"
            ),
        )),
    }
}

#[derive(Clone, Debug)]
enum V1Event {
    GameStart,
    Trigger(String),
    Interaction(String),
    Signal(String),
    Timer(f32),
}

#[derive(Clone, Debug)]
enum V1Condition {
    Flag(String, bool),
    CounterAtLeast(String, i32),
}

fn parse_behavior_v1(source: &str) -> Result<BehaviorParseReport, BehaviorParseError> {
    let mut id = None;
    let mut event = None;
    let mut conditions = Vec::new();
    let mut actions = Vec::new();
    let mut saw_header = false;
    for (index, raw) in source.lines().enumerate() {
        let line_number = index + 1;
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if !saw_header {
            saw_header = true;
            continue;
        }
        let tokens: Vec<_> = line.split_whitespace().collect();
        match tokens.as_slice() {
            ["id", value] => {
                if id.replace((*value).to_string()).is_some() {
                    return Err(parse_error(Some(line_number), "id is repeated"));
                }
            }
            ["event", values @ ..] => {
                if event
                    .replace(parse_v1_event(values, line_number)?)
                    .is_some()
                {
                    return Err(parse_error(Some(line_number), "event is repeated"));
                }
            }
            ["condition", values @ ..] => {
                conditions.push(parse_v1_condition(values, line_number)?);
            }
            ["action", values @ ..] => {
                actions.push(parse_action_kind(values, line_number)?);
            }
            [record, ..] => {
                return Err(parse_error(
                    Some(line_number),
                    format!("unknown v1 record '{record}'"),
                ));
            }
            [] => {}
        }
    }
    let id = id.ok_or_else(|| parse_error(None, "behavior is missing an id record"))?;
    validate_identifier(&id, "behavior id").map_err(|message| parse_error(None, message))?;
    let event = event.ok_or_else(|| parse_error(None, "behavior is missing an event record"))?;
    if actions.is_empty() {
        return Err(parse_error(None, "behavior needs at least one action"));
    }

    let mut nodes = Vec::with_capacity(1 + conditions.len() + actions.len());
    nodes.push(BehaviorNode {
        id: "event".to_string(),
        kind: match event {
            V1Event::GameStart => BehaviorNodeKind::GameStart,
            V1Event::Trigger(trigger) => BehaviorNodeKind::TriggerEnter { trigger },
            V1Event::Interaction(target) => BehaviorNodeKind::Interaction { target },
            V1Event::Signal(signal) => BehaviorNodeKind::Signal { signal },
            V1Event::Timer(seconds) => BehaviorNodeKind::Timer { seconds },
        },
        position: [80.0, 160.0],
        label: String::new(),
    });
    for (index, condition) in conditions.into_iter().enumerate() {
        nodes.push(BehaviorNode {
            id: format!("condition-{:04}", index + 1),
            kind: match condition {
                V1Condition::Flag(key, value) => BehaviorNodeKind::FlagEquals { key, value },
                V1Condition::CounterAtLeast(key, value) => {
                    BehaviorNodeKind::CounterAtLeast { key, value }
                }
            },
            position: [320.0 + index as f32 * 240.0, 160.0],
            label: String::new(),
        });
    }
    let condition_count = nodes.len() - 1;
    for (index, kind) in actions.into_iter().enumerate() {
        nodes.push(BehaviorNode {
            id: format!("action-{:04}", index + 1),
            kind,
            position: [320.0 + (condition_count + index) as f32 * 240.0, 160.0],
            label: String::new(),
        });
    }
    let mut edges = Vec::new();
    for index in 0..nodes.len().saturating_sub(1) {
        let from_port = if index > 0 && nodes[index].kind.family() == BehaviorNodeFamily::Condition
        {
            "true"
        } else {
            "out"
        };
        edges.push(BehaviorEdge {
            id: format!("edge-{:04}", index + 1),
            from_node: nodes[index].id.clone(),
            from_port: from_port.to_string(),
            to_node: nodes[index + 1].id.clone(),
            to_port: "in".to_string(),
        });
    }
    let asset = BehaviorAsset {
        version: BEHAVIOR_ASSET_VERSION,
        id: id.clone(),
        metadata: BehaviorMetadata {
            name: id,
            description: String::new(),
            values: BTreeMap::new(),
        },
        nodes,
        edges,
        groups: Vec::new(),
    };
    asset.compile().map_err(|error| {
        parse_error(
            None,
            error
                .diagnostics
                .first()
                .map_or_else(|| error.to_string(), |value| value.message.clone()),
        )
    })?;
    Ok(BehaviorParseReport {
        asset,
        source_version: BehaviorSourceVersion::V1,
        migration_notes: vec![
            "v1 source was mapped to deterministic stable node and edge IDs in memory".to_string(),
            "save remains v1-compatible until an explicit graph upgrade is requested".to_string(),
        ],
    })
}

fn parse_behavior_v2(source: &str) -> Result<BehaviorParseReport, BehaviorParseError> {
    let mut asset = BehaviorAsset {
        version: BEHAVIOR_ASSET_VERSION,
        id: String::new(),
        metadata: BehaviorMetadata::default(),
        nodes: Vec::new(),
        edges: Vec::new(),
        groups: Vec::new(),
    };
    let mut saw_header = false;
    for (index, raw) in source.lines().enumerate() {
        let line_number = index + 1;
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.len() > 16 * 1024 {
            return Err(parse_error(
                Some(line_number),
                "record exceeds the 16 KiB line limit",
            ));
        }
        if !saw_header {
            saw_header = true;
            continue;
        }
        let tokens: Vec<_> = line.split_whitespace().collect();
        match tokens.as_slice() {
            ["id", value] => asset.id = decode_field(value, line_number)?,
            ["name", value] => asset.metadata.name = decode_field(value, line_number)?,
            ["description", value] => {
                asset.metadata.description = decode_field(value, line_number)?;
            }
            ["meta", key, value] => {
                asset.metadata.values.insert(
                    decode_field(key, line_number)?,
                    decode_field(value, line_number)?,
                );
            }
            ["node", id, x, y, kind @ ..] if !kind.is_empty() => {
                if asset.nodes.len() >= MAX_BEHAVIOR_NODES {
                    return Err(parse_error(
                        Some(line_number),
                        format!("behavior exceeds the {MAX_BEHAVIOR_NODES} node limit"),
                    ));
                }
                asset.nodes.push(BehaviorNode {
                    id: decode_field(id, line_number)?,
                    position: [
                        parse_f32(x, "node x", line_number)?,
                        parse_f32(y, "node y", line_number)?,
                    ],
                    kind: parse_node_kind(kind, line_number)?,
                    label: String::new(),
                });
            }
            ["label", node_id, label] => {
                let node_id = decode_field(node_id, line_number)?;
                let node = asset
                    .nodes
                    .iter_mut()
                    .find(|node| node.id == node_id)
                    .ok_or_else(|| {
                        parse_error(
                            Some(line_number),
                            format!("label references unknown preceding node '{node_id}'"),
                        )
                    })?;
                node.label = decode_field(label, line_number)?;
            }
            ["edge", id, from_node, from_port, to_node, to_port] => {
                if asset.edges.len() >= MAX_BEHAVIOR_EDGES {
                    return Err(parse_error(
                        Some(line_number),
                        format!("behavior exceeds the {MAX_BEHAVIOR_EDGES} edge limit"),
                    ));
                }
                asset.edges.push(BehaviorEdge {
                    id: decode_field(id, line_number)?,
                    from_node: decode_field(from_node, line_number)?,
                    from_port: decode_field(from_port, line_number)?,
                    to_node: decode_field(to_node, line_number)?,
                    to_port: decode_field(to_port, line_number)?,
                });
            }
            ["group", id, collapsed, label, members @ ..] => {
                if asset.groups.len() >= MAX_BEHAVIOR_GROUPS {
                    return Err(parse_error(
                        Some(line_number),
                        format!("behavior exceeds the {MAX_BEHAVIOR_GROUPS} group limit"),
                    ));
                }
                asset.groups.push(BehaviorGroup {
                    id: decode_field(id, line_number)?,
                    collapsed: parse_bool(collapsed, line_number)?,
                    label: decode_field(label, line_number)?,
                    node_ids: members
                        .iter()
                        .map(|member| decode_field(member, line_number))
                        .collect::<Result<Vec<_>, _>>()?,
                });
            }
            [record, ..] => {
                return Err(parse_error(
                    Some(line_number),
                    format!("unknown or malformed v2 record '{record}'"),
                ));
            }
            [] => {}
        }
    }
    if asset.id.is_empty() {
        return Err(parse_error(None, "behavior is missing an id record"));
    }
    Ok(BehaviorParseReport {
        asset,
        source_version: BehaviorSourceVersion::V2,
        migration_notes: Vec::new(),
    })
}

fn parse_v1_event(tokens: &[&str], line: usize) -> Result<V1Event, BehaviorParseError> {
    match tokens {
        ["game_start"] => Ok(V1Event::GameStart),
        ["trigger", id] => Ok(V1Event::Trigger((*id).to_string())),
        ["interaction", id] => Ok(V1Event::Interaction((*id).to_string())),
        ["signal", id] => Ok(V1Event::Signal((*id).to_string())),
        ["timer", seconds] => Ok(V1Event::Timer(parse_f32(seconds, "timer", line)?)),
        _ => Err(parse_error(Some(line), "malformed v1 event")),
    }
}

fn parse_v1_condition(tokens: &[&str], line: usize) -> Result<V1Condition, BehaviorParseError> {
    match tokens {
        ["flag", key, value] => Ok(V1Condition::Flag(
            (*key).to_string(),
            parse_bool(value, line)?,
        )),
        ["counter_at_least", key, value] => Ok(V1Condition::CounterAtLeast(
            (*key).to_string(),
            value
                .parse()
                .map_err(|_| parse_error(Some(line), "invalid counter threshold"))?,
        )),
        _ => Err(parse_error(Some(line), "malformed v1 condition")),
    }
}

fn parse_node_kind(tokens: &[&str], line: usize) -> Result<BehaviorNodeKind, BehaviorParseError> {
    match tokens {
        ["game_start"] => Ok(BehaviorNodeKind::GameStart),
        ["timer", seconds] => Ok(BehaviorNodeKind::Timer {
            seconds: parse_f32(seconds, "timer", line)?,
        }),
        ["signal", signal] => Ok(BehaviorNodeKind::Signal {
            signal: decode_field(signal, line)?,
        }),
        ["trigger_enter", trigger] => Ok(BehaviorNodeKind::TriggerEnter {
            trigger: decode_field(trigger, line)?,
        }),
        ["trigger_exit", trigger] => Ok(BehaviorNodeKind::TriggerExit {
            trigger: decode_field(trigger, line)?,
        }),
        ["interaction", target] => Ok(BehaviorNodeKind::Interaction {
            target: decode_field(target, line)?,
        }),
        ["sequence"] => Ok(BehaviorNodeKind::Sequence),
        ["branch"] => Ok(BehaviorNodeKind::Branch),
        ["parallel"] => Ok(BehaviorNodeKind::Parallel),
        ["wait", seconds] => Ok(BehaviorNodeKind::Wait {
            seconds: parse_f32(seconds, "wait", line)?,
        }),
        ["once", key] => Ok(BehaviorNodeKind::Once {
            key: decode_field(key, line)?,
        }),
        ["gate", key, open] => Ok(BehaviorNodeKind::Gate {
            key: decode_field(key, line)?,
            open_when: parse_bool(open, line)?,
        }),
        ["reroute"] => Ok(BehaviorNodeKind::Reroute),
        ["flag_equals", key, value] => Ok(BehaviorNodeKind::FlagEquals {
            key: decode_field(key, line)?,
            value: parse_bool(value, line)?,
        }),
        ["counter_at_least", key, value] => Ok(BehaviorNodeKind::CounterAtLeast {
            key: decode_field(key, line)?,
            value: value
                .parse()
                .map_err(|_| parse_error(Some(line), "invalid counter threshold"))?,
        }),
        ["entity_visible", id, value] => Ok(BehaviorNodeKind::EntityVisible {
            id: decode_field(id, line)?,
            value: parse_bool(value, line)?,
        }),
        ["entity_enabled", id, value] => Ok(BehaviorNodeKind::EntityEnabled {
            id: decode_field(id, line)?,
            value: parse_bool(value, line)?,
        }),
        ["entity_has_tag", id, tag] => Ok(BehaviorNodeKind::EntityHasTag {
            id: decode_field(id, line)?,
            tag: decode_field(tag, line)?,
        }),
        ["reference_exists", kind, id] => Ok(BehaviorNodeKind::ReferenceExists {
            kind: parse_reference_kind(kind, line)?,
            id: decode_field(id, line)?,
        }),
        ["world", command @ ..] if !command.is_empty() => {
            parse_world_command(command, line).map(BehaviorNodeKind::WorldAction)
        }
        ["host", effect @ ..] if !effect.is_empty() => {
            parse_host_effect(effect, line).map(BehaviorNodeKind::HostEffect)
        }
        ["comment", text] => Ok(BehaviorNodeKind::Comment {
            text: decode_field(text, line)?,
        }),
        _ => Err(parse_error(Some(line), "unknown or malformed node kind")),
    }
}

fn parse_action_kind(tokens: &[&str], line: usize) -> Result<BehaviorNodeKind, BehaviorParseError> {
    match tokens {
        ["play_sound", id] => Ok(BehaviorNodeKind::HostEffect(
            BehaviorHostEffect::PlaySound {
                id: (*id).to_string(),
            },
        )),
        _ => parse_world_command(tokens, line).map(BehaviorNodeKind::WorldAction),
    }
}

fn parse_world_command(tokens: &[&str], line: usize) -> Result<WorldCommand, BehaviorParseError> {
    let decode = |value: &&str| decode_field(value, line);
    match tokens {
        ["set_entity_visible", id, value] => Ok(WorldCommand::SetEntityVisible {
            id: decode(id)?,
            visible: parse_bool(value, line)?,
        }),
        ["toggle_entity_visible", id] => Ok(WorldCommand::ToggleEntityVisible { id: decode(id)? }),
        ["set_entity_enabled", id, value] => Ok(WorldCommand::SetEntityEnabled {
            id: decode(id)?,
            enabled: parse_bool(value, line)?,
        }),
        ["toggle_entity_enabled", id] => Ok(WorldCommand::ToggleEntityEnabled { id: decode(id)? }),
        ["translate_entity", id, x, y, z] => Ok(WorldCommand::TranslateEntity {
            id: decode(id)?,
            delta: Vec3::new(
                parse_f32(x, "x", line)?,
                parse_f32(y, "y", line)?,
                parse_f32(z, "z", line)?,
            ),
        }),
        ["move_entity_to_spawn", id, spawn] => Ok(WorldCommand::MoveEntityToSpawn {
            id: decode(id)?,
            spawn: decode(spawn)?,
        }),
        ["set_light_intensity", id, intensity] => Ok(WorldCommand::SetLightIntensity {
            id: decode(id)?,
            intensity: parse_f32(intensity, "intensity", line)?,
        }),
        ["move_player_to_spawn", spawn] => Ok(WorldCommand::MovePlayerToSpawn {
            spawn: decode(spawn)?,
        }),
        ["set_camera_profile", id] => Ok(WorldCommand::SetCameraProfile { id: decode(id)? }),
        ["set_controller_profile", id] => {
            Ok(WorldCommand::SetControllerProfile { id: decode(id)? })
        }
        ["start_transition", id] => Ok(WorldCommand::StartTransition { id: decode(id)? }),
        ["run_sequence", id] => Ok(WorldCommand::RunSequence { id: decode(id)? }),
        ["set_flag", key, value] => Ok(WorldCommand::SetFlag {
            key: decode(key)?,
            value: parse_bool(value, line)?,
        }),
        ["toggle_flag", key] => Ok(WorldCommand::ToggleFlag { key: decode(key)? }),
        ["set_counter", key, value] => Ok(WorldCommand::SetCounter {
            key: decode(key)?,
            value: value
                .parse()
                .map_err(|_| parse_error(Some(line), "invalid counter value"))?,
        }),
        ["add_counter", key, delta] => Ok(WorldCommand::AddCounter {
            key: decode(key)?,
            delta: delta
                .parse()
                .map_err(|_| parse_error(Some(line), "invalid counter delta"))?,
        }),
        ["emit_signal", signal] => Ok(WorldCommand::EmitSignal {
            signal: decode(signal)?,
        }),
        _ => Err(parse_error(Some(line), "unknown or malformed world action")),
    }
}

fn parse_host_effect(
    tokens: &[&str],
    line: usize,
) -> Result<BehaviorHostEffect, BehaviorParseError> {
    let id = |value: &&str| decode_field(value, line);
    match tokens {
        ["play_sound", value] => Ok(BehaviorHostEffect::PlaySound { id: id(value)? }),
        ["show_dialogue", value] => Ok(BehaviorHostEffect::ShowDialogue { id: id(value)? }),
        ["show_ui", value] => Ok(BehaviorHostEffect::ShowUi { id: id(value)? }),
        ["hide_ui", value] => Ok(BehaviorHostEffect::HideUi { id: id(value)? }),
        _ => Err(parse_error(Some(line), "unknown or malformed host effect")),
    }
}

pub fn serialize_behavior_v2(asset: &BehaviorAsset) -> Result<String, String> {
    if asset.version != BEHAVIOR_ASSET_VERSION {
        return Err(format!(
            "cannot serialize behavior version {}; expected {}",
            asset.version, BEHAVIOR_ASSET_VERSION
        ));
    }
    if asset.nodes.len() > MAX_BEHAVIOR_NODES
        || asset.edges.len() > MAX_BEHAVIOR_EDGES
        || asset.groups.len() > MAX_BEHAVIOR_GROUPS
    {
        return Err("behavior exceeds a v2 collection limit".to_string());
    }
    let mut source = format!("{BEHAVIOR_V2_HEADER}\nid {}\n", encode_field(&asset.id));
    if !asset.metadata.name.is_empty() {
        source.push_str(&format!("name {}\n", encode_field(&asset.metadata.name)));
    }
    if !asset.metadata.description.is_empty() {
        source.push_str(&format!(
            "description {}\n",
            encode_field(&asset.metadata.description)
        ));
    }
    for (key, value) in &asset.metadata.values {
        source.push_str(&format!(
            "meta {} {}\n",
            encode_field(key),
            encode_field(value)
        ));
    }
    for node in &asset.nodes {
        if !node.position[0].is_finite() || !node.position[1].is_finite() {
            return Err(format!(
                "node '{}' position must contain finite numbers",
                node.id
            ));
        }
        source.push_str(&format!(
            "node {} {} {} {}\n",
            encode_field(&node.id),
            format_number(node.position[0]),
            format_number(node.position[1]),
            node_kind_wire(&node.kind)?
        ));
        if !node.label.is_empty() {
            source.push_str(&format!(
                "label {} {}\n",
                encode_field(&node.id),
                encode_field(&node.label)
            ));
        }
    }
    for edge in &asset.edges {
        source.push_str(&format!(
            "edge {} {} {} {} {}\n",
            encode_field(&edge.id),
            encode_field(&edge.from_node),
            encode_field(&edge.from_port),
            encode_field(&edge.to_node),
            encode_field(&edge.to_port)
        ));
    }
    for group in &asset.groups {
        source.push_str(&format!(
            "group {} {} {}",
            encode_field(&group.id),
            group.collapsed,
            encode_field(&group.label)
        ));
        for member in &group.node_ids {
            source.push(' ');
            source.push_str(&encode_field(member));
        }
        source.push('\n');
    }
    if source.len() > MAX_BEHAVIOR_SOURCE_BYTES {
        Err(format!(
            "serialized behavior exceeds the {MAX_BEHAVIOR_SOURCE_BYTES} byte limit"
        ))
    } else {
        Ok(source)
    }
}

fn node_kind_wire(kind: &BehaviorNodeKind) -> Result<String, String> {
    let wire = match kind {
        BehaviorNodeKind::GameStart => "game_start".to_string(),
        BehaviorNodeKind::Timer { seconds } => format!("timer {}", format_number(*seconds)),
        BehaviorNodeKind::Signal { signal } => format!("signal {}", encode_field(signal)),
        BehaviorNodeKind::TriggerEnter { trigger } => {
            format!("trigger_enter {}", encode_field(trigger))
        }
        BehaviorNodeKind::TriggerExit { trigger } => {
            format!("trigger_exit {}", encode_field(trigger))
        }
        BehaviorNodeKind::Interaction { target } => {
            format!("interaction {}", encode_field(target))
        }
        BehaviorNodeKind::Sequence => "sequence".to_string(),
        BehaviorNodeKind::Branch => "branch".to_string(),
        BehaviorNodeKind::Parallel => "parallel".to_string(),
        BehaviorNodeKind::Wait { seconds } => format!("wait {}", format_number(*seconds)),
        BehaviorNodeKind::Once { key } => format!("once {}", encode_field(key)),
        BehaviorNodeKind::Gate { key, open_when } => {
            format!("gate {} {open_when}", encode_field(key))
        }
        BehaviorNodeKind::Reroute => "reroute".to_string(),
        BehaviorNodeKind::FlagEquals { key, value } => {
            format!("flag_equals {} {value}", encode_field(key))
        }
        BehaviorNodeKind::CounterAtLeast { key, value } => {
            format!("counter_at_least {} {value}", encode_field(key))
        }
        BehaviorNodeKind::EntityVisible { id, value } => {
            format!("entity_visible {} {value}", encode_field(id))
        }
        BehaviorNodeKind::EntityEnabled { id, value } => {
            format!("entity_enabled {} {value}", encode_field(id))
        }
        BehaviorNodeKind::EntityHasTag { id, tag } => {
            format!("entity_has_tag {} {}", encode_field(id), encode_field(tag))
        }
        BehaviorNodeKind::ReferenceExists { kind, id } => format!(
            "reference_exists {} {}",
            reference_kind_wire(*kind),
            encode_field(id)
        ),
        BehaviorNodeKind::WorldAction(command) => {
            format!("world {}", world_command_wire(command)?)
        }
        BehaviorNodeKind::HostEffect(effect) => format!("host {}", host_effect_wire(effect)),
        BehaviorNodeKind::Comment { text } => format!("comment {}", encode_field(text)),
    };
    Ok(wire)
}

fn world_command_wire(command: &WorldCommand) -> Result<String, String> {
    let wire = match command {
        WorldCommand::SetEntityVisible { id, visible } => {
            format!("set_entity_visible {} {visible}", encode_field(id))
        }
        WorldCommand::ToggleEntityVisible { id } => {
            format!("toggle_entity_visible {}", encode_field(id))
        }
        WorldCommand::SetEntityEnabled { id, enabled } => {
            format!("set_entity_enabled {} {enabled}", encode_field(id))
        }
        WorldCommand::ToggleEntityEnabled { id } => {
            format!("toggle_entity_enabled {}", encode_field(id))
        }
        WorldCommand::TranslateEntity { id, delta } => format!(
            "translate_entity {} {} {} {}",
            encode_field(id),
            format_number(delta.x),
            format_number(delta.y),
            format_number(delta.z)
        ),
        WorldCommand::MoveEntityToSpawn { id, spawn } => format!(
            "move_entity_to_spawn {} {}",
            encode_field(id),
            encode_field(spawn)
        ),
        WorldCommand::SetLightIntensity { id, intensity } => format!(
            "set_light_intensity {} {}",
            encode_field(id),
            format_number(*intensity)
        ),
        WorldCommand::SetCameraProfile { id } => {
            format!("set_camera_profile {}", encode_field(id))
        }
        WorldCommand::SetControllerProfile { id } => {
            format!("set_controller_profile {}", encode_field(id))
        }
        WorldCommand::StartTransition { id } => {
            format!("start_transition {}", encode_field(id))
        }
        WorldCommand::RunSequence { id } => format!("run_sequence {}", encode_field(id)),
        WorldCommand::MovePlayerToSpawn { spawn } => {
            format!("move_player_to_spawn {}", encode_field(spawn))
        }
        WorldCommand::SetFlag { key, value } => {
            format!("set_flag {} {value}", encode_field(key))
        }
        WorldCommand::ToggleFlag { key } => format!("toggle_flag {}", encode_field(key)),
        WorldCommand::SetCounter { key, value } => {
            format!("set_counter {} {value}", encode_field(key))
        }
        WorldCommand::AddCounter { key, delta } => {
            format!("add_counter {} {delta}", encode_field(key))
        }
        WorldCommand::EmitSignal { signal } => {
            format!("emit_signal {}", encode_field(signal))
        }
        WorldCommand::PlaySound { id } => format!("play_sound {}", encode_field(id)),
        WorldCommand::SetEntityTransform { .. }
        | WorldCommand::SetSpawn { .. }
        | WorldCommand::IfFlag { .. }
        | WorldCommand::IfCounterAtLeast { .. } => {
            return Err(
                "complex or host-only WorldCommand is not serializable in behavior v2; use typed nodes"
                    .to_string(),
            );
        }
    };
    Ok(wire)
}

fn host_effect_wire(effect: &BehaviorHostEffect) -> String {
    match effect {
        BehaviorHostEffect::PlaySound { id } => format!("play_sound {}", encode_field(id)),
        BehaviorHostEffect::ShowDialogue { id } => format!("show_dialogue {}", encode_field(id)),
        BehaviorHostEffect::ShowUi { id } => format!("show_ui {}", encode_field(id)),
        BehaviorHostEffect::HideUi { id } => format!("hide_ui {}", encode_field(id)),
    }
}

fn reference_kind_wire(kind: BehaviorReferenceKind) -> &'static str {
    match kind {
        BehaviorReferenceKind::Entity => "entity",
        BehaviorReferenceKind::Spawn => "spawn",
        BehaviorReferenceKind::Light => "light",
        BehaviorReferenceKind::Trigger => "trigger",
        BehaviorReferenceKind::Interaction => "interaction",
        BehaviorReferenceKind::Transition => "transition",
        BehaviorReferenceKind::Sequence => "sequence",
        BehaviorReferenceKind::CameraProfile => "camera",
        BehaviorReferenceKind::ControllerProfile => "controller",
        BehaviorReferenceKind::Asset => "asset",
        BehaviorReferenceKind::Signal => "signal",
    }
}

fn parse_reference_kind(
    value: &str,
    line: usize,
) -> Result<BehaviorReferenceKind, BehaviorParseError> {
    match value {
        "entity" => Ok(BehaviorReferenceKind::Entity),
        "spawn" => Ok(BehaviorReferenceKind::Spawn),
        "light" => Ok(BehaviorReferenceKind::Light),
        "trigger" => Ok(BehaviorReferenceKind::Trigger),
        "interaction" => Ok(BehaviorReferenceKind::Interaction),
        "transition" => Ok(BehaviorReferenceKind::Transition),
        "sequence" => Ok(BehaviorReferenceKind::Sequence),
        "camera" => Ok(BehaviorReferenceKind::CameraProfile),
        "controller" => Ok(BehaviorReferenceKind::ControllerProfile),
        "asset" => Ok(BehaviorReferenceKind::Asset),
        "signal" => Ok(BehaviorReferenceKind::Signal),
        _ => Err(parse_error(Some(line), "unknown reference kind")),
    }
}

fn node_references(kind: &BehaviorNodeKind) -> Vec<(BehaviorReferenceKind, &str)> {
    match kind {
        BehaviorNodeKind::TriggerEnter { trigger } | BehaviorNodeKind::TriggerExit { trigger } => {
            vec![(BehaviorReferenceKind::Trigger, trigger)]
        }
        BehaviorNodeKind::Interaction { target } => {
            vec![(BehaviorReferenceKind::Interaction, target)]
        }
        BehaviorNodeKind::EntityVisible { id, .. }
        | BehaviorNodeKind::EntityEnabled { id, .. }
        | BehaviorNodeKind::EntityHasTag { id, .. } => {
            vec![(BehaviorReferenceKind::Entity, id)]
        }
        BehaviorNodeKind::ReferenceExists { kind, id } => vec![(*kind, id)],
        BehaviorNodeKind::WorldAction(command) => command_references(command),
        _ => Vec::new(),
    }
}

fn command_references(command: &WorldCommand) -> Vec<(BehaviorReferenceKind, &str)> {
    match command {
        WorldCommand::SetEntityVisible { id, .. }
        | WorldCommand::ToggleEntityVisible { id }
        | WorldCommand::SetEntityEnabled { id, .. }
        | WorldCommand::ToggleEntityEnabled { id }
        | WorldCommand::SetEntityTransform { id, .. }
        | WorldCommand::TranslateEntity { id, .. } => {
            vec![(BehaviorReferenceKind::Entity, id)]
        }
        WorldCommand::MoveEntityToSpawn { id, spawn } => vec![
            (BehaviorReferenceKind::Entity, id),
            (BehaviorReferenceKind::Spawn, spawn),
        ],
        WorldCommand::SetLightIntensity { id, .. } => {
            vec![(BehaviorReferenceKind::Light, id)]
        }
        WorldCommand::SetSpawn { id, .. } | WorldCommand::MovePlayerToSpawn { spawn: id } => {
            vec![(BehaviorReferenceKind::Spawn, id)]
        }
        WorldCommand::SetCameraProfile { id } => {
            vec![(BehaviorReferenceKind::CameraProfile, id)]
        }
        WorldCommand::SetControllerProfile { id } => {
            vec![(BehaviorReferenceKind::ControllerProfile, id)]
        }
        WorldCommand::StartTransition { id } => {
            vec![(BehaviorReferenceKind::Transition, id)]
        }
        WorldCommand::RunSequence { id } => vec![(BehaviorReferenceKind::Sequence, id)],
        _ => Vec::new(),
    }
}

fn host_effect_id(effect: &BehaviorHostEffect) -> &str {
    match effect {
        BehaviorHostEffect::PlaySound { id }
        | BehaviorHostEffect::ShowDialogue { id }
        | BehaviorHostEffect::ShowUi { id }
        | BehaviorHostEffect::HideUi { id } => id,
    }
}

fn command_primary_identifier(command: &WorldCommand) -> Option<(&str, &'static str)> {
    match command {
        WorldCommand::SetEntityVisible { id, .. }
        | WorldCommand::ToggleEntityVisible { id }
        | WorldCommand::SetEntityEnabled { id, .. }
        | WorldCommand::ToggleEntityEnabled { id }
        | WorldCommand::SetEntityTransform { id, .. }
        | WorldCommand::TranslateEntity { id, .. }
        | WorldCommand::MoveEntityToSpawn { id, .. }
        | WorldCommand::SetLightIntensity { id, .. }
        | WorldCommand::SetSpawn { id, .. }
        | WorldCommand::SetCameraProfile { id }
        | WorldCommand::SetControllerProfile { id }
        | WorldCommand::StartTransition { id }
        | WorldCommand::RunSequence { id }
        | WorldCommand::PlaySound { id } => Some((id, "command target")),
        WorldCommand::MovePlayerToSpawn { spawn } => Some((spawn, "spawn")),
        WorldCommand::SetFlag { key, .. }
        | WorldCommand::ToggleFlag { key }
        | WorldCommand::SetCounter { key, .. }
        | WorldCommand::AddCounter { key, .. }
        | WorldCommand::IfFlag { key, .. }
        | WorldCommand::IfCounterAtLeast { key, .. } => Some((key, "state key")),
        WorldCommand::EmitSignal { signal } => Some((signal, "signal")),
    }
}

fn validate_world_command(command: &WorldCommand) -> Result<(), String> {
    if let Some((id, label)) = command_primary_identifier(command) {
        validate_identifier(id, label)?;
    }
    match command {
        WorldCommand::TranslateEntity { delta, .. }
            if !delta.x.is_finite() || !delta.y.is_finite() || !delta.z.is_finite() =>
        {
            Err("translation must contain finite numbers".to_string())
        }
        WorldCommand::SetLightIntensity { intensity, .. }
            if !intensity.is_finite() || *intensity < 0.0 =>
        {
            Err("light intensity must be a non-negative finite number".to_string())
        }
        WorldCommand::SetEntityTransform { .. }
        | WorldCommand::SetSpawn { .. }
        | WorldCommand::IfFlag { .. }
        | WorldCommand::IfCounterAtLeast { .. }
        | WorldCommand::PlaySound { .. } => Err(
            "complex or host-only WorldCommand is not serializable in behavior v2; use typed nodes"
                .to_string(),
        ),
        _ => Ok(()),
    }
}

fn validate_identifier(value: &str, label: &str) -> Result<(), String> {
    if value.is_empty()
        || value.len() > 160
        || !value.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '_' | '-' | '.' | '/')
        })
    {
        return Err(format!(
            "{label} must use 1-160 letters, numbers, '.', '/', '_' or '-'"
        ));
    }
    Ok(())
}

fn parse_f32(value: &str, label: &str, line: usize) -> Result<f32, BehaviorParseError> {
    let value = value
        .parse::<f32>()
        .map_err(|_| parse_error(Some(line), format!("invalid {label}")))?;
    value
        .is_finite()
        .then_some(value)
        .ok_or_else(|| parse_error(Some(line), format!("non-finite {label}")))
}

fn parse_bool(value: &str, line: usize) -> Result<bool, BehaviorParseError> {
    match value {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(parse_error(Some(line), "expected true or false")),
    }
}

fn format_number(value: f32) -> String {
    let mut output = format!("{value:.6}");
    while output.contains('.') && output.ends_with('0') {
        output.pop();
    }
    if output.ends_with('.') {
        output.push('0');
    }
    output
}

fn encode_field(value: &str) -> String {
    if value.is_empty() {
        return "%00".to_string();
    }
    let mut encoded = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.' | b'/') {
            encoded.push(char::from(byte));
        } else {
            encoded.push('%');
            encoded.push_str(&format!("{byte:02X}"));
        }
    }
    encoded
}

fn decode_field(value: &str, line: usize) -> Result<String, BehaviorParseError> {
    if value == "%00" {
        return Ok(String::new());
    }
    let bytes = value.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            if index + 2 >= bytes.len() {
                return Err(parse_error(Some(line), "truncated percent escape"));
            }
            let high = hex_value(bytes[index + 1])
                .ok_or_else(|| parse_error(Some(line), "invalid percent escape"))?;
            let low = hex_value(bytes[index + 2])
                .ok_or_else(|| parse_error(Some(line), "invalid percent escape"))?;
            decoded.push((high << 4) | low);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(decoded)
        .map_err(|_| parse_error(Some(line), "field escape is not valid UTF-8"))
}

fn hex_value(value: u8) -> Option<u8> {
    match value {
        b'0'..=b'9' => Some(value - b'0'),
        b'a'..=b'f' => Some(value - b'a' + 10),
        b'A'..=b'F' => Some(value - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Transform3D, WorldBuilder};

    fn empty_runtime() -> WorldRuntime {
        WorldRuntime::new(WorldBuilder::new().build())
    }

    fn node(id: &str, kind: BehaviorNodeKind) -> BehaviorNode {
        BehaviorNode {
            id: id.to_string(),
            kind,
            position: [0.0, 0.0],
            label: String::new(),
        }
    }

    fn edge(id: &str, from: &str, port: &str, to: &str, input: &str) -> BehaviorEdge {
        BehaviorEdge {
            id: id.to_string(),
            from_node: from.to_string(),
            from_port: port.to_string(),
            to_node: to.to_string(),
            to_port: input.to_string(),
        }
    }

    fn asset(nodes: Vec<BehaviorNode>, edges: Vec<BehaviorEdge>) -> BehaviorAsset {
        BehaviorAsset {
            version: BEHAVIOR_ASSET_VERSION,
            id: "test".to_string(),
            metadata: BehaviorMetadata::default(),
            nodes,
            edges,
            groups: Vec::new(),
        }
    }

    #[test]
    fn v1_migration_is_stable_and_executes_learning_trigger() {
        let source = "lantern_behavior 1\nid welcome\nevent trigger welcome\naction emit_signal tutorial_started\n";
        let first = BehaviorAsset::parse(source).expect("parse");
        let second = BehaviorAsset::parse(source).expect("parse again");
        assert_eq!(first, second);
        assert_eq!(first.source_version, BehaviorSourceVersion::V1);
        assert_eq!(first.asset.nodes[0].id, "event");
        assert_eq!(first.asset.nodes[1].id, "action-0001");

        let program = first.asset.compile().expect("compile");
        let mut runtime = BehaviorRuntime::new(program);
        assert_eq!(
            runtime.dispatch(&BehaviorEvent::TriggerEnter("welcome".into())),
            1
        );
        let mut world = empty_runtime();
        let report = runtime.advance(0.0, &mut world, &mut NoopBehaviorHost);
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert!(matches!(
            report.world_commands.as_slice(),
            [WorldCommand::EmitSignal { signal }] if signal == "tutorial_started"
        ));
    }

    #[test]
    fn v2_graph_source_round_trip_is_structurally_identical() {
        let graph = asset(
            vec![
                node("start", BehaviorNodeKind::GameStart),
                node(
                    "say",
                    BehaviorNodeKind::HostEffect(BehaviorHostEffect::ShowDialogue {
                        id: "intro.card".to_string(),
                    }),
                ),
            ],
            vec![edge("start-say", "start", "out", "say", "in")],
        );
        let source = graph.serialize_v2().expect("serialize");
        let reparsed = BehaviorAsset::parse(&source).expect("reparse");
        assert_eq!(reparsed.source_version, BehaviorSourceVersion::V2);
        assert_eq!(reparsed.asset, graph);
    }

    #[test]
    fn incomplete_v2_graph_round_trips_while_diagnostics_block_execution() {
        let graph = asset(
            vec![
                node("start", BehaviorNodeKind::GameStart),
                node(
                    "unfinished",
                    BehaviorNodeKind::WorldAction(WorldCommand::SetFlag {
                        key: "ready".to_string(),
                        value: true,
                    }),
                ),
            ],
            Vec::new(),
        );
        let source = graph.serialize_v2().expect("serialize incomplete graph");
        let reparsed = BehaviorAsset::parse(&source).expect("parse incomplete graph");
        assert_eq!(reparsed.asset, graph);
        let diagnostics = reparsed.asset.diagnostics();
        assert!(diagnostics.iter().any(|value| value.code == "BHV027"));
        assert!(reparsed.asset.compile().is_err());
    }

    #[test]
    fn compiler_rejects_type_mismatch_and_unbounded_flow_cycle() {
        let typed = asset(
            vec![
                node("start", BehaviorNodeKind::GameStart),
                node("branch", BehaviorNodeKind::Branch),
            ],
            vec![
                edge("flow", "start", "out", "branch", "in"),
                edge("wrong", "start", "out", "branch", "condition"),
            ],
        );
        let error = typed.compile().expect_err("type mismatch");
        assert!(error.diagnostics.iter().any(|value| value.code == "BHV026"));

        let cyclic = asset(
            vec![
                node("start", BehaviorNodeKind::GameStart),
                node("a", BehaviorNodeKind::Reroute),
                node("b", BehaviorNodeKind::Reroute),
            ],
            vec![
                edge("start-a", "start", "out", "a", "in"),
                edge("a-b", "a", "out", "b", "in"),
                edge("b-a", "b", "out", "a", "in"),
            ],
        );
        let error = cyclic.compile().expect_err("cycle");
        assert!(error.diagnostics.iter().any(|value| value.code == "BHV030"));
    }

    #[test]
    fn branch_produces_deterministic_trace_and_state() {
        let graph = asset(
            vec![
                node("start", BehaviorNodeKind::GameStart),
                node(
                    "condition",
                    BehaviorNodeKind::FlagEquals {
                        key: "ready".to_string(),
                        value: true,
                    },
                ),
                node("branch", BehaviorNodeKind::Branch),
                node(
                    "yes",
                    BehaviorNodeKind::WorldAction(WorldCommand::SetCounter {
                        key: "result".to_string(),
                        value: 1,
                    }),
                ),
                node(
                    "no",
                    BehaviorNodeKind::WorldAction(WorldCommand::SetCounter {
                        key: "result".to_string(),
                        value: -1,
                    }),
                ),
            ],
            vec![
                edge("01", "start", "out", "branch", "in"),
                edge("02", "condition", "value", "branch", "condition"),
                edge("03", "branch", "true", "yes", "in"),
                edge("04", "branch", "false", "no", "in"),
            ],
        );
        let mut world = empty_runtime();
        world.state_mut().set_flag("ready", true);
        let mut runtime = BehaviorRuntime::new(graph.compile().expect("compile"));
        runtime.dispatch(&BehaviorEvent::GameStart);
        let report = runtime.advance(0.0, &mut world, &mut NoopBehaviorHost);
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert_eq!(world.state().counter("result"), 1);
        assert_eq!(report.executed_nodes, vec!["start", "branch", "yes"]);
        assert!(report.trace.iter().any(|value| {
            value.node_id == "branch" && value.phase == BehaviorTracePhase::Condition
        }));
    }

    #[test]
    fn wait_and_breakpoint_are_resumable_and_deterministic() {
        let graph = asset(
            vec![
                node("start", BehaviorNodeKind::GameStart),
                node("wait", BehaviorNodeKind::Wait { seconds: 0.5 }),
                node(
                    "done",
                    BehaviorNodeKind::WorldAction(WorldCommand::SetFlag {
                        key: "done".to_string(),
                        value: true,
                    }),
                ),
            ],
            vec![
                edge("01", "start", "out", "wait", "in"),
                edge("02", "wait", "out", "done", "in"),
            ],
        );
        let mut runtime = BehaviorRuntime::new(graph.compile().expect("compile"));
        runtime.set_breakpoint("done", true);
        runtime.dispatch(&BehaviorEvent::GameStart);
        let mut world = empty_runtime();
        assert_eq!(
            runtime
                .advance(0.0, &mut world, &mut NoopBehaviorHost)
                .executed_nodes,
            vec!["start", "wait"]
        );
        assert!(
            runtime
                .advance(0.49, &mut world, &mut NoopBehaviorHost)
                .executed_nodes
                .is_empty()
        );
        let paused = runtime.advance(0.01, &mut world, &mut NoopBehaviorHost);
        assert!(paused.paused);
        assert!(!world.state().flag("done"));
        runtime.step_once();
        let stepped = runtime.advance(0.0, &mut world, &mut NoopBehaviorHost);
        assert_eq!(stepped.executed_nodes, vec!["done"]);
        assert!(stepped.paused);
        assert!(world.state().flag("done"));
    }

    #[test]
    fn reference_diagnostics_identify_the_node() {
        let graph = asset(
            vec![
                node("start", BehaviorNodeKind::GameStart),
                node(
                    "move",
                    BehaviorNodeKind::WorldAction(WorldCommand::TranslateEntity {
                        id: "missing".to_string(),
                        delta: Vec3::new(1.0, 0.0, 0.0),
                    }),
                ),
            ],
            vec![edge("01", "start", "out", "move", "in")],
        );
        let mut references = BehaviorReferenceCatalog::default();
        references.entities.insert("other".to_string());
        let error = graph
            .compile_with_references(&references)
            .expect_err("missing entity");
        assert!(
            error.diagnostics.iter().any(|value| {
                value.code == "BHV050" && value.node_id.as_deref() == Some("move")
            })
        );
    }

    #[test]
    fn reference_catalog_reads_world_identities() {
        let world = WorldBuilder::new()
            .entity("crate", "cube", Transform3D::default())
            .build();
        let references = BehaviorReferenceCatalog::from_world(&world);
        assert!(references.entities.contains("crate"));
    }
}
