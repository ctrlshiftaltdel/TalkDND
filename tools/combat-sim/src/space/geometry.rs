use super::*;

/// Distance from any point in a zone to any other point in the same zone.
pub const SAME_ZONE_DISTANCE: i32 = 0;

/// Zone tag shown for a grid cell that has no legend zone.
pub const OPEN_ZONE: &str = "open";

/// A combatant's location.
///
/// Zone scenes use [`Position::Zone`]; grid scenes use [`Position::Cell`].
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Hash)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Position {
    Zone { zone: String },
    Cell { x: i32, y: i32 },
}

impl Position {
    pub fn zone(zone: impl Into<String>) -> Self {
        Self::Zone { zone: zone.into() }
    }

    pub fn cell(x: i32, y: i32) -> Self {
        Self::Cell { x, y }
    }

    pub fn cell_coords(&self) -> Option<(i32, i32)> {
        match self {
            Self::Cell { x, y } => Some((*x, *y)),
            Self::Zone { .. } => None,
        }
    }

    pub fn zone_id(&self) -> Option<&str> {
        match self {
            Self::Zone { zone } => Some(zone),
            Self::Cell { .. } => None,
        }
    }
}

// ---------------------------------------------------------------------------
// Additive spatial types (P1)
// ---------------------------------------------------------------------------
//
// These types coexist with `Position` and `SceneMode`; the engine keeps using
// the old representations until P5. Units: x/y are 5-ft grid squares, z and
// every other height/distance is feet.

/// Feet per grid square.
pub const FEET_PER_CELL: i32 = 5;

/// Inclusive bound for a stored grid coordinate, used by validation.
pub const MAX_GRID_COORD: i32 = 10_000;

/// Inclusive bound for a stored altitude or fall distance.
pub const MAX_ALTITUDE_FT: i32 = 100_000;

/// Inclusive bound for one footprint edge, in cells.
pub const MAX_FOOTPRINT_CELLS: u32 = 20;

/// Inclusive bound for a stored volume height.
pub const MAX_VOLUME_HEIGHT_FT: i32 = 10_000;

/// A rejected spatial value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpatialError {
    CoordinateOutOfRange {
        x: i32,
        y: i32,
    },
    AltitudeOutOfRange {
        z: i32,
    },
    FallDistanceOutOfRange {
        distance_ft: i32,
    },
    InvalidFootprint {
        width: u32,
        depth: u32,
    },
    InvalidVolume {
        width: u32,
        depth: u32,
        height_ft: i32,
    },
    InvalidHeight {
        height_ft: i32,
    },
    InvalidArea {
        size_ft: i32,
        width_ft: Option<i32>,
    },
    InvalidFlightState {
        flight: FlightState,
        altitude_ft: i32,
    },
    UnsupportedShape {
        shape: AreaShape,
        shapes: AoeShapes,
    },
    MissingAreaDirection {
        shape: AreaShape,
    },
    UnsupportedInZone {
        shape: AreaShape,
    },
    AreaTooLarge {
        size_ft: i32,
        limit_ft: i32,
    },
    UnknownPosition {
        position: String,
    },
    EmptyTerrainId,
    EmptyBlockerId,
    InvalidMovementMap {
        width: i32,
        height: i32,
        cells: usize,
    },
    InvalidBudget {
        budget_ft: i32,
    },
    InvalidDistance {
        distance_ft: i32,
    },
    InvalidDirection {
        dx: i32,
        dy: i32,
    },
    PoseMismatch {
        expected: Footprint,
        actual: Footprint,
    },
}

impl fmt::Display for SpatialError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CoordinateOutOfRange { x, y } => write!(
                f,
                "grid coordinate ({x}, {y}) is outside -{MAX_GRID_COORD}..={MAX_GRID_COORD}"
            ),
            Self::AltitudeOutOfRange { z } => write!(
                f,
                "altitude {z} ft is outside 0..={MAX_ALTITUDE_FT} ft"
            ),
            Self::FallDistanceOutOfRange { distance_ft } => write!(
                f,
                "fall distance {distance_ft} ft is outside 0..={MAX_ALTITUDE_FT} ft"
            ),
            Self::InvalidFootprint { width, depth } => write!(
                f,
                "footprint {width}x{depth} cells is outside 1..={MAX_FOOTPRINT_CELLS} cells per edge"
            ),
            Self::InvalidVolume {
                width,
                depth,
                height_ft,
            } => write!(
                f,
                "volume {width}x{depth} cells x {height_ft} ft is outside the supported range"
            ),
            Self::InvalidHeight { height_ft } => write!(
                f,
                "height {height_ft} ft is outside 1..={MAX_VOLUME_HEIGHT_FT} ft"
            ),
            Self::InvalidArea { size_ft, width_ft } => {
                write!(f, "area size {size_ft} ft")?;
                if let Some(width) = width_ft {
                    write!(f, " / width {width} ft")?;
                }
                f.write_str(" must be positive")
            }
            Self::InvalidFlightState {
                flight,
                altitude_ft,
            } => write!(
                f,
                "flight state {flight:?} is not valid at altitude {altitude_ft} ft"
            ),
            Self::UnsupportedShape { shape, shapes } => {
                write!(f, "area shape {shape:?} is not supported by {shapes:?}")
            }
            Self::MissingAreaDirection { shape } => write!(
                f,
                "area shape {shape:?} needs a facing direction but the pose has none"
            ),
            Self::UnsupportedInZone { shape } => write!(
                f,
                "area shape {shape:?} has no exact zone-graph representation"
            ),
            Self::AreaTooLarge { size_ft, limit_ft } => write!(
                f,
                "area size {size_ft} ft is outside the supported 1..={limit_ft} ft range"
            ),
            Self::UnknownPosition { position } => {
                write!(f, "position {position} is not in the zone graph")
            }
            Self::EmptyTerrainId => f.write_str("terrain volume id must not be empty"),
            Self::EmptyBlockerId => f.write_str("spatial blocker id must not be empty"),
            Self::InvalidMovementMap {
                width,
                height,
                cells,
            } => write!(
                f,
                "movement map {width}x{height} needs {} cells but got {cells}",
                i64::from(*width) * i64::from(*height)
            ),
            Self::InvalidBudget { budget_ft } => {
                write!(f, "movement budget {budget_ft} ft must not be negative")
            }
            Self::InvalidDistance { distance_ft } => {
                write!(f, "movement distance {distance_ft} ft must not be negative")
            }
            Self::InvalidDirection { dx, dy } => write!(
                f,
                "movement direction ({dx}, {dy}) must be one grid step"
            ),
            Self::PoseMismatch { expected, actual } => write!(
                f,
                "pose footprint {actual:?} does not match the mover footprint {expected:?}"
            ),
        }
    }
}

impl std::error::Error for SpatialError {}

/// A grid cell. x/y are 5-ft squares; z is altitude in feet above the floor.
#[derive(
    Serialize, Deserialize, Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash,
)]
#[serde(deny_unknown_fields)]
pub struct CellPos {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

/// Contract alias for a 3D grid position.
pub type GridPosition3 = CellPos;

impl CellPos {
    pub const ORIGIN: Self = Self { x: 0, y: 0, z: 0 };

    pub fn new(x: i32, y: i32, z: i32) -> Result<Self, SpatialError> {
        let cell = Self { x, y, z };
        cell.validate()?;
        Ok(cell)
    }

    pub fn validate(&self) -> Result<(), SpatialError> {
        if !(-MAX_GRID_COORD..=MAX_GRID_COORD).contains(&self.x)
            || !(-MAX_GRID_COORD..=MAX_GRID_COORD).contains(&self.y)
        {
            return Err(SpatialError::CoordinateOutOfRange {
                x: self.x,
                y: self.y,
            });
        }
        if !(0..=MAX_ALTITUDE_FT).contains(&self.z) {
            return Err(SpatialError::AltitudeOutOfRange { z: self.z });
        }
        Ok(())
    }
}

/// Footprint in cells on the ground plane.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(deny_unknown_fields)]
pub struct Footprint {
    pub width: u32,
    pub depth: u32,
}

impl Footprint {
    pub const ONE: Self = Self { width: 1, depth: 1 };

    pub fn new(width: u32, depth: u32) -> Result<Self, SpatialError> {
        let footprint = Self { width, depth };
        footprint.validate()?;
        Ok(footprint)
    }

    /// Default footprint from a creature size. Unknown sizes stay 1x1.
    pub fn for_size(size: Size) -> Self {
        let edge = match size {
            Size::Large => 2,
            Size::Huge => 3,
            Size::Gargantuan => 4,
            Size::Tiny | Size::Small | Size::Medium | Size::Unknown => 1,
        };
        Self {
            width: edge,
            depth: edge,
        }
    }

    pub fn validate(&self) -> Result<(), SpatialError> {
        if self.width == 0
            || self.depth == 0
            || self.width > MAX_FOOTPRINT_CELLS
            || self.depth > MAX_FOOTPRINT_CELLS
        {
            return Err(SpatialError::InvalidFootprint {
                width: self.width,
                depth: self.depth,
            });
        }
        Ok(())
    }
}

impl Default for Footprint {
    fn default() -> Self {
        Self::ONE
    }
}

/// Vertical extent in feet; width/depth are cells.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(deny_unknown_fields)]
pub struct Volume {
    pub width: u32,
    pub depth: u32,
    pub height_ft: i32,
}

impl Volume {
    pub fn new(width: u32, depth: u32, height_ft: i32) -> Result<Self, SpatialError> {
        let volume = Self {
            width,
            depth,
            height_ft,
        };
        volume.validate()?;
        Ok(volume)
    }

    /// Default volume from a creature size. Tiny's 2.5 ft height is rounded up
    /// to 3 ft because [`Volume`] stores whole feet.
    pub fn for_size(size: Size) -> Self {
        let footprint = Footprint::for_size(size);
        let height_ft = match size {
            Size::Tiny => 3,
            Size::Small | Size::Medium | Size::Unknown => 5,
            Size::Large => 10,
            Size::Huge => 15,
            Size::Gargantuan => 20,
        };
        Self {
            width: footprint.width,
            depth: footprint.depth,
            height_ft,
        }
    }

    pub fn validate(&self) -> Result<(), SpatialError> {
        if self.width == 0
            || self.depth == 0
            || self.width > MAX_FOOTPRINT_CELLS
            || self.depth > MAX_FOOTPRINT_CELLS
            || self.height_ft <= 0
            || self.height_ft > MAX_VOLUME_HEIGHT_FT
        {
            return Err(SpatialError::InvalidVolume {
                width: self.width,
                depth: self.depth,
                height_ft: self.height_ft,
            });
        }
        Ok(())
    }
}

impl Default for Volume {
    fn default() -> Self {
        Self::for_size(Size::Medium)
    }
}

/// Facing is opt-in; it stays `None` unless the profile enables it.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Facing {
    North,
    East,
    South,
    West,
}

/// A footprint anchored at its top-left cell, plus optional facing.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SpatialPose {
    pub cell: CellPos,
    pub footprint: Footprint,
    #[serde(default)]
    pub facing: Option<Facing>,
}

impl SpatialPose {
    pub fn new(
        cell: CellPos,
        footprint: Footprint,
        facing: Option<Facing>,
    ) -> Result<Self, SpatialError> {
        let pose = Self {
            cell,
            footprint,
            facing,
        };
        pose.validate()?;
        Ok(pose)
    }

    pub fn validate(&self) -> Result<(), SpatialError> {
        self.cell.validate()?;
        self.footprint.validate()
    }

    /// Converts an old 2D cell into a ground pose. Old zones stay zones and
    /// return `None`; they are never turned into a metric grid.
    pub fn from_position(position: &Position, size: Size) -> Option<Self> {
        match position {
            Position::Cell { x, y } => Some(Self {
                cell: CellPos { x: *x, y: *y, z: 0 },
                footprint: Footprint::for_size(size),
                facing: None,
            }),
            Position::Zone { .. } => None,
        }
    }

    /// Every cell covered by the footprint at the pose's altitude band.
    pub fn covers(&self) -> Vec<CellPos> {
        let mut cells = Vec::with_capacity((self.footprint.width * self.footprint.depth) as usize);
        for dy in 0..self.footprint.depth {
            for dx in 0..self.footprint.width {
                cells.push(CellPos {
                    x: self.cell.x + dx as i32,
                    y: self.cell.y + dy as i32,
                    z: self.cell.z,
                });
            }
        }
        cells
    }
}

/// Flight mode stored with a combatant.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum FlightState {
    #[default]
    Grounded,
    Flying,
    Hovering,
    Falling,
}

/// Vertical runtime state; P4 owns fall resolution, P1 only stores it.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[serde(deny_unknown_fields)]
pub struct VerticalState {
    #[serde(default)]
    pub altitude_ft: i32,
    #[serde(default)]
    pub flight: FlightState,
    #[serde(default)]
    pub fall_distance_ft: i32,
}

impl VerticalState {
    pub fn new(
        altitude_ft: i32,
        flight: FlightState,
        fall_distance_ft: i32,
    ) -> Result<Self, SpatialError> {
        let vertical = Self {
            altitude_ft,
            flight,
            fall_distance_ft,
        };
        vertical.validate()?;
        Ok(vertical)
    }

    pub fn grounded() -> Self {
        Self::default()
    }

    pub fn validate(&self) -> Result<(), SpatialError> {
        if !(0..=MAX_ALTITUDE_FT).contains(&self.altitude_ft) {
            return Err(SpatialError::AltitudeOutOfRange {
                z: self.altitude_ft,
            });
        }
        if !(0..=MAX_ALTITUDE_FT).contains(&self.fall_distance_ft) {
            return Err(SpatialError::FallDistanceOutOfRange {
                distance_ft: self.fall_distance_ft,
            });
        }
        if self.flight == FlightState::Grounded && self.altitude_ft != 0 {
            return Err(SpatialError::InvalidFlightState {
                flight: self.flight,
                altitude_ft: self.altitude_ft,
            });
        }
        Ok(())
    }
}

/// A named solid terrain block anchored at a grid cell.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TerrainVolume {
    pub id: String,
    pub cell: CellPos,
    pub footprint: Footprint,
    pub height_ft: i32,
}

impl TerrainVolume {
    pub fn new(
        id: impl Into<String>,
        cell: CellPos,
        footprint: Footprint,
        height_ft: i32,
    ) -> Result<Self, SpatialError> {
        let terrain = Self {
            id: id.into(),
            cell,
            footprint,
            height_ft,
        };
        terrain.validate()?;
        Ok(terrain)
    }

    pub fn validate(&self) -> Result<(), SpatialError> {
        if self.id.trim().is_empty() {
            return Err(SpatialError::EmptyTerrainId);
        }
        self.cell.validate()?;
        self.footprint.validate()?;
        if self.height_ft <= 0 || self.height_ft > MAX_VOLUME_HEIGHT_FT {
            return Err(SpatialError::InvalidHeight {
                height_ft: self.height_ft,
            });
        }
        Ok(())
    }
}

/// Diagonal movement policy.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Diagonal {
    #[default]
    Five,
    FiveTenFive,
}

/// Squeezing policy selected by ruleset.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Squeeze {
    #[serde(rename = "edition_2014")]
    Edition2014,
    #[default]
    #[serde(rename = "edition_2024")]
    Edition2024,
    Forbid,
}

/// 3D distance policy.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Distance3d {
    #[default]
    Chebyshev,
    ManhattanPlusVertical,
}

/// Available area shapes: five for 2014, six (adds Emanation) for 2024.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum AoeShapes {
    Five,
    #[default]
    Six,
}

impl AoeShapes {
    pub fn supports(self, shape: AreaShape) -> bool {
        match shape {
            AreaShape::Emanation => self == Self::Six,
            AreaShape::Sphere
            | AreaShape::Cone
            | AreaShape::Cube
            | AreaShape::Cylinder
            | AreaShape::Line => true,
        }
    }
}

/// Area shapes. Emanation is available only with [`AoeShapes::Six`].
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum AreaShape {
    Sphere,
    Cone,
    Cube,
    Cylinder,
    Line,
    Emanation,
}

/// Engine-facing area specification (frozen contract v1).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[serde(deny_unknown_fields)]
pub struct AreaSpecV1 {
    pub shape: AreaShape,
    pub size_ft: i32,
    #[serde(default)]
    pub width_ft: Option<i32>,
}

impl AreaSpecV1 {
    pub fn new(
        shape: AreaShape,
        size_ft: i32,
        width_ft: Option<i32>,
    ) -> Result<Self, SpatialError> {
        let area = Self {
            shape,
            size_ft,
            width_ft,
        };
        area.validate()?;
        Ok(area)
    }

    pub fn validate(&self) -> Result<(), SpatialError> {
        if self.size_ft <= 0 || self.width_ft.is_some_and(|width| width <= 0) {
            return Err(SpatialError::InvalidArea {
                size_ft: self.size_ft,
                width_ft: self.width_ft,
            });
        }
        Ok(())
    }
}

/// Data-selected spatial rules profile. The profile lives on the scene or
/// encounter, never as a global constant.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SpatialProfile {
    #[serde(default)]
    pub diagonal: Diagonal,
    #[serde(default)]
    pub squeeze: Squeeze,
    #[serde(default = "default_creature_cover")]
    pub creature_cover: Cover,
    #[serde(default)]
    pub tiny_sharing: bool,
    #[serde(default)]
    pub facing: bool,
    #[serde(default)]
    pub flanking: bool,
    #[serde(default)]
    pub distance_3d: Distance3d,
    #[serde(default)]
    pub aoe_shapes: AoeShapes,
}

/// Name used by the task packet for the same profile.
pub type SpatialRulesProfile = SpatialProfile;

pub(super) fn default_creature_cover() -> Cover {
    Cover::Half
}

impl Default for SpatialProfile {
    fn default() -> Self {
        Self::for_ruleset(None)
    }
}

impl SpatialProfile {
    /// Ruleset defaults from the frozen matrix. Unknown or missing rulesets use
    /// the project default (2024).
    pub fn for_ruleset(ruleset: Option<&str>) -> Self {
        let is_2014 = ruleset.is_some_and(|value| value.trim() == "2014");
        Self {
            diagonal: Diagonal::Five,
            squeeze: if is_2014 {
                Squeeze::Edition2014
            } else {
                Squeeze::Edition2024
            },
            creature_cover: Cover::Half,
            tiny_sharing: false,
            facing: false,
            flanking: false,
            distance_3d: Distance3d::Chebyshev,
            aoe_shapes: if is_2014 {
                AoeShapes::Five
            } else {
                AoeShapes::Six
            },
        }
    }

    /// Validates an area against this profile's shape set.
    pub fn validate_area(&self, area: &AreaSpecV1) -> Result<(), SpatialError> {
        area.validate()?;
        if self.aoe_shapes.supports(area.shape) {
            Ok(())
        } else {
            Err(SpatialError::UnsupportedShape {
                shape: area.shape,
                shapes: self.aoe_shapes,
            })
        }
    }
}

/// One step of a movement route.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MoveStep {
    /// Where the mover ends after this step.
    pub position: Position,
    /// Movement cost in feet (difficult terrain doubled).
    pub cost: i32,
    /// Edge distance in feet (difficult terrain not applied).
    pub edge_distance: i32,
    /// Climb check required by this edge, if any.
    pub climb: Option<ClimbSpec>,
    /// Whether a locked door blocks this step.
    pub locked: bool,
    /// Destination elevation minus source elevation.
    pub elevation_change: i32,
}

/// Everything the engine needs to know about where creatures are.
pub trait Space {
    fn mode(&self) -> SceneMode;

    /// Distance used for reach and range in feet.
    fn distance(&self, from: &Position, to: &Position) -> Option<i32>;

    /// Shortest movement cost in feet (difficult terrain doubled).
    fn travel_distance(&self, from: &Position, to: &Position) -> Option<i32>;

    /// Whether `to` is within `reach` feet for a melee attack.
    fn can_reach(&self, from: &Position, to: &Position, reach: i32) -> bool;

    /// Cover the target has against attacks from the attacker.
    fn cover(&self, attacker: &Position, target: &Position) -> Cover;

    /// Light level at a position.
    fn light_at(&self, at: &Position) -> Light;

    /// Route from `from` to `to`, step by step. Blocked positions are grid
    /// cells occupied by hostiles; zone graphs ignore them.
    fn move_route(
        &self,
        from: &Position,
        to: &Position,
        blocked: &[Position],
    ) -> Option<Vec<MoveStep>>;

    /// Adjacent movement steps.
    fn neighbours(&self, at: &Position) -> Vec<MoveStep>;

    /// Positions inside an area centred on `center`.
    fn area_positions(&self, center: &Position, radius: i32) -> Vec<Position>;

    /// All positions belonging to a zone (a grid zone can cover many cells).
    fn zone_positions(&self, zone: &str) -> Vec<Position>;

    /// Every valid position in the scene (zone nodes or open grid cells).
    fn all_positions(&self) -> Vec<Position>;

    /// Zone tag at a position, when the position belongs to one.
    fn zone_of(&self, at: &Position) -> Option<String>;

    fn first_zone(&self) -> Option<String>;

    fn has_zone(&self, zone: &str) -> bool;

    /// Whether a position exists and is passable.
    fn contains(&self, at: &Position) -> bool;

    fn elevation(&self, at: &Position) -> i32;

    /// Whether a creature at `observer` threatens a creature leaving
    /// `departure` with a melee attack.
    fn opportunity_threat(&self, observer: &Position, departure: &Position) -> bool;

    /// Whether two positions are adjacent (within one grid cell / 5 ft).
    fn adjacent(&self, a: &Position, b: &Position) -> bool;
}
