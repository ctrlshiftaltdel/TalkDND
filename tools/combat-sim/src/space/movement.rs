mod planning;
mod stepping;

use super::*;

// ---------------------------------------------------------------------------
// P3 movement planner (TASK-0088)
// ---------------------------------------------------------------------------
//
// This is a planning seam, not an executor. It reads an explicit movement map,
// profile and bodies and returns plans; it never changes encounter state. P5
// (#174) is the only task that wires these results into engine/AI/CLI.
//
// Legacy `Space`/`GridSpace`/`ZoneGraph` behaviour is untouched: callers get
// the new semantics only by constructing a `MovementPlanner` explicitly, which
// is the "explicitly enabled profile" boundary from the frozen contract.
//
// The map is a 2D floor plan with a per-cell floor elevation. A grid step may
// change the floor by at most `MAX_ELEVATION_STEP_FT` (a climb); larger rises
// need a route and larger drops belong to P4 falling. Flight/altitude is P4.

/// One grid step may change the floor by at most this many feet.
pub const MAX_ELEVATION_STEP_FT: i32 = 5;

/// Where a movement cell's floor is: normal ground or water.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MovementMedium {
    #[default]
    Ground,
    Water,
}

/// State of a door in a movement cell. Closed and locked doors block entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DoorState {
    #[default]
    None,
    Open,
    Closed,
    Locked,
}

/// One cell of a synthetic movement map.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MovementCell {
    /// A wall or an impassable volume.
    pub blocked: bool,
    /// Difficult Terrain: each foot costs one extra foot.
    pub difficult: bool,
    /// Floor height in feet above the map datum.
    pub elevation_ft: i32,
    pub medium: MovementMedium,
    pub door: DoorState,
}

impl MovementCell {
    pub fn open() -> Self {
        Self::default()
    }

    pub fn wall() -> Self {
        Self {
            blocked: true,
            ..Self::default()
        }
    }

    pub fn difficult() -> Self {
        Self {
            difficult: true,
            ..Self::default()
        }
    }

    pub fn water() -> Self {
        Self {
            medium: MovementMedium::Water,
            ..Self::default()
        }
    }

    pub fn elevated(height_ft: i32) -> Self {
        Self {
            elevation_ft: height_ft,
            ..Self::default()
        }
    }

    pub fn door(state: DoorState) -> Self {
        Self {
            door: state,
            ..Self::default()
        }
    }

    pub fn with_difficult(mut self) -> Self {
        self.difficult = true;
        self
    }

    pub fn with_elevation(mut self, height_ft: i32) -> Self {
        self.elevation_ft = height_ft;
        self
    }

    pub fn with_door(mut self, state: DoorState) -> Self {
        self.door = state;
        self
    }
}

/// A synthetic movement floor. Cells are stored row-major (`y * width + x`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MovementMap {
    width: i32,
    height: i32,
    cells: Vec<MovementCell>,
}

impl MovementMap {
    pub fn new(width: i32, height: i32, cells: Vec<MovementCell>) -> Result<Self, SpatialError> {
        let expected = i64::from(width) * i64::from(height);
        if width <= 0
            || height <= 0
            || width > MAX_GRID_COORD
            || height > MAX_GRID_COORD
            || expected != cells.len() as i64
        {
            return Err(SpatialError::InvalidMovementMap {
                width,
                height,
                cells: cells.len(),
            });
        }
        for cell in &cells {
            if !(0..=MAX_ALTITUDE_FT).contains(&cell.elevation_ft) {
                return Err(SpatialError::AltitudeOutOfRange {
                    z: cell.elevation_ft,
                });
            }
        }
        Ok(Self {
            width,
            height,
            cells,
        })
    }

    /// An all-open ground map. Dimensions must be positive and bounded.
    pub fn open(width: i32, height: i32) -> Self {
        assert!(
            width > 0 && height > 0 && width <= MAX_GRID_COORD && height <= MAX_GRID_COORD,
            "movement map dimensions must be within 1..=MAX_GRID_COORD"
        );
        let count = (width as usize).saturating_mul(height as usize);
        Self {
            width,
            height,
            cells: vec![MovementCell::open(); count],
        }
    }

    pub fn width(&self) -> i32 {
        self.width
    }

    pub fn height(&self) -> i32 {
        self.height
    }

    fn index(&self, x: i32, y: i32) -> Option<usize> {
        if x < 0 || y < 0 || x >= self.width || y >= self.height {
            None
        } else {
            Some((y * self.width + x) as usize)
        }
    }

    pub fn cell(&self, x: i32, y: i32) -> Option<MovementCell> {
        self.index(x, y).map(|index| self.cells[index])
    }

    pub fn in_bounds(&self, x: i32, y: i32) -> bool {
        self.index(x, y).is_some()
    }

    pub fn bounds(&self) -> GridBounds {
        GridBounds {
            width: self.width,
            height: self.height,
        }
    }
}

/// Movement modes the planner can select for one edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveMode {
    Walk,
    Climb,
    Swim,
}

/// Speeds that remove the climb/swim movement penalty. Zero means "no matching
/// speed". Walk speed is the caller-provided budget, not a capability here.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MoveCapabilities {
    pub climb_ft: i32,
    pub swim_ft: i32,
}

impl MoveCapabilities {
    pub fn with_climb(mut self, feet: i32) -> Self {
        self.climb_ft = feet;
        self
    }

    pub fn with_swim(mut self, feet: i32) -> Self {
        self.swim_ft = feet;
        self
    }

    pub fn has_climb(&self) -> bool {
        self.climb_ft > 0
    }

    pub fn has_swim(&self) -> bool {
        self.swim_ft > 0
    }
}

/// Another creature in the scene plus the two facts that change traversal:
/// whether it is an ally and whether it is Incapacitated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraversalCreature {
    pub body: SpatialBody,
    pub ally: bool,
    pub incapacitated: bool,
}

impl TraversalCreature {
    pub fn new(body: SpatialBody, ally: bool, incapacitated: bool) -> Self {
        Self {
            body,
            ally,
            incapacitated,
        }
    }

    pub fn ally(body: SpatialBody) -> Self {
        Self::new(body, true, false)
    }

    pub fn hostile(body: SpatialBody) -> Self {
        Self::new(body, false, false)
    }
}

/// An observer whose reach may be left by a voluntary move. The planner only
/// marks the potential trigger; visibility, reactions and order stay in P5.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpportunityObserver {
    pub body: SpatialBody,
    pub reach_ft: i32,
}

impl OpportunityObserver {
    pub fn new(body: SpatialBody, reach_ft: i32) -> Self {
        Self { body, reach_ft }
    }
}

/// Why a move is unavailable. Variant order is the reporting priority used
/// when several frontier blocks compete for one explanation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum MoveBlock {
    Door,
    LockedDoor,
    Wall,
    Occupied,
    EndOccupied,
    TooNarrow,
    OutOfBounds,
    Height,
    TooSteep,
    Drop,
    NoPath,
    NotAdjacent,
    InvalidPose,
}

impl MoveBlock {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Door => "door",
            Self::LockedDoor => "locked_door",
            Self::Wall => "wall",
            Self::Occupied => "occupied",
            Self::EndOccupied => "end_occupied",
            Self::TooNarrow => "too_narrow",
            Self::OutOfBounds => "out_of_bounds",
            Self::Height => "height",
            Self::TooSteep => "too_steep",
            Self::Drop => "drop",
            Self::NoPath => "no_path",
            Self::NotAdjacent => "not_adjacent",
            Self::InvalidPose => "invalid_pose",
        }
    }
}

/// A point the engine must process; the planner never resolves it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MoveTrigger {
    /// The mover enters a cell; the engine checks area effects there.
    AreaEntry { at: CellPos },
    /// The edge squeezes through a narrow opening.
    Squeeze { at: CellPos, disadvantage: bool },
    /// The edge changes the floor height.
    Climb {
        from: CellPos,
        to: CellPos,
        elevation_change_ft: i32,
    },
    /// A voluntary move leaves an observer's reach (potential opportunity attack).
    LeavesReach {
        observer: String,
        from: CellPos,
        to: CellPos,
    },
}

/// One planned movement edge. Cost includes terrain multipliers; `distance_ft`
/// is the base edge distance (5-10-5 and Manhattan included) before them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MovementEdge {
    pub from: SpatialPose,
    pub to: SpatialPose,
    pub cost_ft: i32,
    pub distance_ft: i32,
    pub mode: MoveMode,
    pub diagonal: bool,
    pub elevation_change_ft: i32,
    pub difficult: bool,
    pub narrow_opening: bool,
    pub creature_space: bool,
    pub squeezed: bool,
    pub triggers: Vec<MoveTrigger>,
}

/// Result of evaluating one adjacent step. Blocked steps never carry an edge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepResult {
    pub from: SpatialPose,
    pub to: SpatialPose,
    pub edge: Option<MovementEdge>,
    pub blocked: Option<MoveBlock>,
    pub blockers: Vec<String>,
    pub explain: Vec<Explain>,
}

impl StepResult {
    pub fn allowed(&self) -> bool {
        self.blocked.is_none() && self.edge.is_some()
    }
}

/// Voluntary or forced movement. Forced movement neither spends the mover's
/// Speed nor provokes opportunity attacks, but still triggers area effects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveKind {
    Voluntary,
    Forced,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MoveRules {
    pub consumes_speed: bool,
    pub provokes_opportunity_attacks: bool,
    pub triggers_area_effects: bool,
}

impl MoveKind {
    pub fn rules(self) -> MoveRules {
        match self {
            Self::Voluntary => MoveRules {
                consumes_speed: true,
                provokes_opportunity_attacks: true,
                triggers_area_effects: true,
            },
            Self::Forced => MoveRules {
                consumes_speed: false,
                provokes_opportunity_attacks: false,
                triggers_area_effects: true,
            },
        }
    }
}

/// A planned voluntary route. `total_cost_ft` is the sum of step costs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MovementPath {
    pub start: SpatialPose,
    pub goal: SpatialPose,
    pub steps: Vec<MovementEdge>,
    pub total_cost_ft: i32,
    pub kind: MoveKind,
    pub explain: Vec<Explain>,
}

/// One pose in a Dijkstra reachable set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReachEntry {
    pub pose: SpatialPose,
    pub cost_ft: i32,
    pub diagonals_parity: u8,
    /// Whether the mover may stop here. Transit-only poses (for example an
    /// ally's space) are reachable but not legal end positions.
    pub end_allowed: bool,
    /// The pose itself needs a squeeze strip (the full footprint does not fit).
    pub squeezed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ReachNode {
    cost_ft: i32,
    parity: u8,
    parent: Option<(CellPos, u8)>,
    edge: Option<MovementEdge>,
}

/// Every pose reachable within a speed budget, plus the parent data needed to
/// reconstruct a path to any entry. Entries are sorted by cost and coordinates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReachableSet {
    pub start: SpatialPose,
    pub budget_ft: i32,
    pub entries: Vec<ReachEntry>,
    pub start_blocked: Option<MoveBlock>,
    pub blockers: Vec<String>,
    pub explain: Vec<Explain>,
    nodes: BTreeMap<(CellPos, u8), ReachNode>,
}

impl ReachableSet {
    /// Cheapest reconstructed path to a pose in the set.
    pub fn path_to(&self, goal: &SpatialPose) -> Option<MovementPath> {
        if goal.footprint != self.start.footprint || goal.facing != self.start.facing {
            return None;
        }
        let entry = self
            .entries
            .iter()
            .find(|entry| entry.pose.cell == goal.cell)?;
        let key = (entry.pose.cell, entry.diagonals_parity);
        Some(reconstruct_path(
            &self.nodes,
            key,
            self.start,
            *goal,
            MoveKind::Voluntary,
        ))
    }

    pub fn cost_to(&self, goal: &SpatialPose) -> Option<i32> {
        self.entries
            .iter()
            .find(|entry| entry.pose.cell == goal.cell)
            .map(|entry| entry.cost_ft)
    }

    pub fn contains(&self, goal: &SpatialPose) -> bool {
        self.cost_to(goal).is_some()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathAlgorithm {
    Auto,
    Dijkstra,
    AStar,
}

/// The three structured terminal outcomes of a path query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanOutcome {
    /// Cheapest path fits the budget.
    Reached(MovementPath),
    /// Cheapest path exists but costs more than the budget.
    OverBudget(MovementPath),
    /// No route exists; `reason` and `blockers` explain the nearest frontier.
    Unreachable {
        reason: MoveBlock,
        blockers: Vec<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathPlan {
    pub start: SpatialPose,
    pub goal: SpatialPose,
    pub budget_ft: i32,
    pub kind: MoveKind,
    /// The algorithm actually used. `Auto` reports A* or the Dijkstra fallback.
    pub algorithm: PathAlgorithm,
    pub outcome: PlanOutcome,
    pub nodes_expanded: usize,
    pub explain: Vec<Explain>,
}

impl PathPlan {
    pub fn is_reached(&self) -> bool {
        matches!(self.outcome, PlanOutcome::Reached(_))
    }

    pub fn path(&self) -> Option<&MovementPath> {
        match &self.outcome {
            PlanOutcome::Reached(path) | PlanOutcome::OverBudget(path) => Some(path),
            PlanOutcome::Unreachable { .. } => None,
        }
    }
}

/// Re-verification verdict for a previously planned path. Execution must run
/// this against current state before each step or at the start of a move.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathVerdict {
    Valid,
    Blocked {
        step_index: usize,
        reason: MoveBlock,
        blockers: Vec<String>,
    },
    CostChanged {
        step_index: usize,
        planned_cost_ft: i32,
        actual_cost_ft: i32,
    },
    OverBudget {
        total_cost_ft: i32,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathCheck {
    pub verdict: PathVerdict,
    pub checked_steps: usize,
    pub explain: Vec<Explain>,
}

/// End-position query result (contract O-05).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EndCheck {
    pub allowed: bool,
    pub reason: Option<MoveBlock>,
    pub blockers: Vec<String>,
    pub squeezed: bool,
    pub explain: Vec<Explain>,
}

/// A straight forced push/pull. `moved_ft` uses geometric distance, not the
/// mover's Speed; difficult terrain does not shorten a push.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForcedMovePlan {
    pub start: SpatialPose,
    pub direction: (i32, i32),
    pub distance_ft: i32,
    pub steps: Vec<MovementEdge>,
    pub moved_ft: i32,
    pub stopped_by: Option<MoveBlock>,
    pub rules: MoveRules,
    pub explain: Vec<Explain>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Axis {
    X,
    Y,
}

#[derive(Debug, Clone)]
pub(super) struct Placement {
    cells: Vec<(i32, i32)>,
    squeezed: bool,
    block: Option<(MoveBlock, Vec<String>)>,
}

impl Placement {
    fn fits(&self) -> bool {
        self.block.is_none()
    }
}

pub(super) struct SearchResult {
    nodes: BTreeMap<(CellPos, u8), ReachNode>,
    goal_key: Option<(CellPos, u8)>,
    expanded: usize,
    goal_blocks: BTreeMap<MoveBlock, BTreeSet<String>>,
    frontier_blocks: BTreeMap<(u32, MoveBlock), BTreeSet<String>>,
}

pub(super) const MOVE_DIRECTIONS: [(i32, i32); 8] = [
    (-1, -1),
    (0, -1),
    (1, -1),
    (-1, 0),
    (1, 0),
    (-1, 1),
    (0, 1),
    (1, 1),
];

/// Ground-plane lower bound used by A*. Vertical is ignored because no edge is
/// cheaper than its ground component. `FiveTenFive` uses the cheapest
/// alternating diagonal pattern, which is a lower bound for any path.
pub fn movement_heuristic(from: &SpatialPose, to: &SpatialPose, profile: &SpatialProfile) -> i32 {
    let (ground, _, _) = ground_distance(from, to, profile);
    ground
}

/// A* is only used when the heuristic above is provably admissible. Every
/// profile combination the frozen contract can express is supported; a future
/// distance policy that cannot be proved must return `false` here and fall back
/// to Dijkstra.
pub fn astar_heuristic_is_admissible(profile: &SpatialProfile) -> bool {
    matches!(
        profile.distance_3d,
        Distance3d::Chebyshev | Distance3d::ManhattanPlusVertical
    )
}

/// Occupancy-, terrain- and footprint-aware movement planning over a
/// [`MovementMap`]. Constructing a planner is the explicit opt-in for the new
/// path semantics; legacy `Space` callers never reach this code until P5.
pub struct MovementPlanner<'a> {
    map: &'a MovementMap,
    profile: &'a SpatialProfile,
    mover: &'a SpatialBody,
    occupants: Vec<&'a TraversalCreature>,
    observers: Vec<&'a OpportunityObserver>,
    capabilities: MoveCapabilities,
}

pub(super) fn blocked_step(
    from: &SpatialPose,
    to: &SpatialPose,
    reason: MoveBlock,
    blockers: Vec<String>,
    code: &'static str,
    detail: impl Into<String>,
) -> StepResult {
    StepResult {
        from: *from,
        to: *to,
        edge: None,
        blocked: Some(reason),
        blockers,
        explain: vec![Explain::new(code, detail)],
    }
}

pub(super) fn reconstruct_path(
    nodes: &BTreeMap<(CellPos, u8), ReachNode>,
    mut key: (CellPos, u8),
    start: SpatialPose,
    goal: SpatialPose,
    kind: MoveKind,
) -> MovementPath {
    let mut steps = Vec::new();
    while let Some(node) = nodes.get(&key) {
        let Some(edge) = node.edge.clone() else {
            break;
        };
        steps.push(edge);
        let Some(parent) = node.parent else {
            break;
        };
        key = parent;
    }
    steps.reverse();
    let total_cost_ft = steps.iter().map(|step| step.cost_ft).sum();
    MovementPath {
        start,
        goal,
        explain: vec![Explain::new(
            "path-reconstruct",
            format!("{} steps from the parent map", steps.len()),
        )],
        steps,
        total_cost_ft,
        kind,
    }
}

pub(super) fn chebyshev(a: CellPos, b: CellPos) -> u32 {
    a.x.saturating_sub(b.x)
        .unsigned_abs()
        .max(a.y.saturating_sub(b.y).unsigned_abs())
}
