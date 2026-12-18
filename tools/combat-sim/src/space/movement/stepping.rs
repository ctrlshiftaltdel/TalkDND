use super::super::*;
use super::*;

impl<'a> MovementPlanner<'a> {
    pub fn new(map: &'a MovementMap, profile: &'a SpatialProfile, mover: &'a SpatialBody) -> Self {
        Self {
            map,
            profile,
            mover,
            occupants: Vec::new(),
            observers: Vec::new(),
            capabilities: MoveCapabilities::default(),
        }
    }

    pub fn with_capabilities(mut self, capabilities: MoveCapabilities) -> Self {
        self.capabilities = capabilities;
        self
    }

    pub fn with_occupants(mut self, occupants: &'a [TraversalCreature]) -> Self {
        self.occupants = occupants.iter().collect();
        self.occupants
            .sort_by(|left, right| left.body.id.cmp(&right.body.id));
        self
    }

    pub fn with_observers(mut self, observers: &'a [OpportunityObserver]) -> Self {
        self.observers = observers.iter().collect();
        self.observers
            .sort_by(|left, right| left.body.id.cmp(&right.body.id));
        self
    }

    pub(super) fn pose_at(&self, cell: CellPos) -> SpatialPose {
        SpatialPose {
            cell,
            footprint: self.mover.pose.footprint,
            facing: self.mover.pose.facing,
        }
    }

    fn body_at(&self, pose: &SpatialPose) -> SpatialBody {
        SpatialBody {
            id: self.mover.id.clone(),
            pose: *pose,
            height_ft: self.mover.height_ft,
            size: self.mover.size,
        }
    }

    fn full_cells(&self, pose: &SpatialPose) -> Vec<(i32, i32)> {
        let mut cells = Vec::with_capacity((pose.footprint.width * pose.footprint.depth) as usize);
        for dy in 0..pose.footprint.depth {
            for dx in 0..pose.footprint.width {
                cells.push((
                    pose.cell.x.saturating_add(dx as i32),
                    pose.cell.y.saturating_add(dy as i32),
                ));
            }
        }
        cells
    }

    /// The one-size-smaller strip used by squeezing. Along X the strip keeps
    /// `depth - 1` rows anchored at the top; along Y it keeps `width - 1`
    /// columns anchored at the left. That is exactly one size smaller.
    fn strip_cells(&self, pose: &SpatialPose, axis: Axis) -> Vec<(i32, i32)> {
        let mut cells = Vec::new();
        match axis {
            Axis::X => {
                let rows = pose.footprint.depth.saturating_sub(1).max(1);
                for dy in 0..rows {
                    for dx in 0..pose.footprint.width {
                        cells.push((
                            pose.cell.x.saturating_add(dx as i32),
                            pose.cell.y.saturating_add(dy as i32),
                        ));
                    }
                }
            }
            Axis::Y => {
                let cols = pose.footprint.width.saturating_sub(1).max(1);
                for dy in 0..pose.footprint.depth {
                    for dx in 0..cols {
                        cells.push((
                            pose.cell.x.saturating_add(dx as i32),
                            pose.cell.y.saturating_add(dy as i32),
                        ));
                    }
                }
            }
        }
        cells
    }

    fn perpendicular_gt_one(&self, pose: &SpatialPose, axis: Axis) -> bool {
        match axis {
            Axis::X => pose.footprint.depth > 1,
            Axis::Y => pose.footprint.width > 1,
        }
    }

    fn cells_block(&self, cells: &[(i32, i32)], z: i32) -> Option<(MoveBlock, Vec<String>)> {
        let mut out_of_bounds = BTreeSet::new();
        let mut walls = BTreeSet::new();
        let mut doors = BTreeSet::new();
        let mut locked = BTreeSet::new();
        let mut heights = BTreeSet::new();
        for &(x, y) in cells {
            let Some(cell) = self.map.cell(x, y) else {
                out_of_bounds.insert(format!("cell:{x},{y}"));
                continue;
            };
            if cell.blocked {
                walls.insert(format!("cell:{x},{y}"));
                continue;
            }
            match cell.door {
                DoorState::Closed => {
                    doors.insert(format!("cell:{x},{y}"));
                    continue;
                }
                DoorState::Locked => {
                    locked.insert(format!("cell:{x},{y}"));
                    continue;
                }
                DoorState::None | DoorState::Open => {}
            }
            if cell.elevation_ft != z {
                heights.insert(format!("cell:{x},{y}"));
            }
        }
        if !out_of_bounds.is_empty() {
            return Some((MoveBlock::OutOfBounds, out_of_bounds.into_iter().collect()));
        }
        if !locked.is_empty() {
            return Some((MoveBlock::LockedDoor, locked.into_iter().collect()));
        }
        if !doors.is_empty() {
            return Some((MoveBlock::Door, doors.into_iter().collect()));
        }
        if !walls.is_empty() {
            return Some((MoveBlock::Wall, walls.into_iter().collect()));
        }
        if !heights.is_empty() {
            return Some((MoveBlock::Height, heights.into_iter().collect()));
        }
        None
    }

    /// Effective placement of a pose. The full footprint is preferred. If it
    /// is blocked and the movement axis has a perpendicular edge greater than
    /// one, the one-size-smaller strip is tried:
    /// - 2014/2024 squeeze: a fitting strip is a legal squeezed placement.
    /// - `Forbid`: a fitting strip is reported as `TooNarrow`.
    ///
    /// Out-of-bounds is never fixed by squeezing. A strip that avoids a wall,
    /// door or height seam in the rest of the footprint is legal; if the strip
    /// runs into the blocker too, that blocker is reported.
    fn placement(&self, pose: &SpatialPose, axis: Option<Axis>) -> Placement {
        let full = self.full_cells(pose);
        let Some(block) = self.cells_block(&full, pose.cell.z) else {
            return Placement {
                cells: full,
                squeezed: false,
                block: None,
            };
        };
        let Some(axis) = axis else {
            return Placement {
                cells: full,
                squeezed: false,
                block: Some(block),
            };
        };
        if !self.perpendicular_gt_one(pose, axis) || block.0 == MoveBlock::OutOfBounds {
            return Placement {
                cells: full,
                squeezed: false,
                block: Some(block),
            };
        }
        let strip = self.strip_cells(pose, axis);
        if let Some(strip_block) = self.cells_block(&strip, pose.cell.z) {
            return Placement {
                cells: strip,
                squeezed: false,
                block: Some(strip_block),
            };
        }
        if self.profile.squeeze == Squeeze::Forbid {
            return Placement {
                cells: strip,
                squeezed: false,
                block: Some((MoveBlock::TooNarrow, block.1)),
            };
        }
        Placement {
            cells: strip,
            squeezed: true,
            block: None,
        }
    }

    pub(super) fn full_fits(&self, pose: &SpatialPose) -> bool {
        self.placement(pose, None).fits()
    }

    fn may_pass_through(&self, other: &TraversalCreature) -> bool {
        if other.incapacitated || other.ally || other.body.size == Size::Tiny {
            return true;
        }
        let mover = i32::from(size_rank(self.mover.size));
        let other_rank = i32::from(size_rank(other.body.size));
        (mover - other_rank).abs() >= 2
    }

    fn end_occupancy(&self, pose: &SpatialPose, cells: &[(i32, i32)]) -> (bool, Vec<String>) {
        let mut blockers = BTreeSet::new();
        for occupant in &self.occupants {
            if occupant.body.id == self.mover.id {
                continue;
            }
            let occupant_cells = occupant.body.cells();
            let overlaps = occupant_cells.iter().any(|occupant_cell| {
                cells.iter().any(|&(x, y)| {
                    occupant_cell.x == x
                        && occupant_cell.y == y
                        && vertical_overlap(
                            pose.cell.z,
                            self.mover.height_ft,
                            occupant_cell.z,
                            occupant.body.height_ft,
                        )
                })
            });
            if overlaps && !can_share_cell(&self.body_at(pose), &occupant.body, self.profile) {
                blockers.insert(occupant.body.id.clone());
            }
        }
        (blockers.is_empty(), blockers.into_iter().collect())
    }

    fn end_check(
        &self,
        pose: &SpatialPose,
        placement: &Placement,
        squeezed: bool,
        mut explain: Vec<Explain>,
    ) -> EndCheck {
        let (allowed, blockers) = self.end_occupancy(pose, &placement.cells);
        if allowed {
            explain.push(Explain::new(
                "end-ok",
                if squeezed {
                    "squeezed pose is a legal end position"
                } else {
                    "footprint volume is free"
                },
            ));
            EndCheck {
                allowed: true,
                reason: None,
                blockers: Vec::new(),
                squeezed,
                explain,
            }
        } else {
            explain.push(Explain::new(
                "end-occupied",
                "the body may not willingly end in another body's space",
            ));
            EndCheck {
                allowed: false,
                reason: Some(MoveBlock::EndOccupied),
                blockers,
                squeezed,
                explain,
            }
        }
    }

    /// May the mover end its move at `pose`? Checks bounds, every effective
    /// footprint cell, the floor level, doors/walls and O-05 occupancy.
    pub fn can_end_at(&self, pose: &SpatialPose) -> EndCheck {
        let explain = vec![Explain::new(
            "end-check",
            format!(
                "{}x{} footprint at ({},{},{})",
                pose.footprint.width, pose.footprint.depth, pose.cell.x, pose.cell.y, pose.cell.z
            ),
        )];
        if pose.validate().is_err() {
            return EndCheck {
                allowed: false,
                reason: Some(MoveBlock::InvalidPose),
                blockers: Vec::new(),
                squeezed: false,
                explain,
            };
        }
        let full = self.placement(pose, None);
        if full.fits() {
            return self.end_check(pose, &full, false, explain);
        }
        let (reason, blockers) = full
            .block
            .clone()
            .expect("a non-fitting placement carries a block");
        if reason != MoveBlock::OutOfBounds
            && (pose.footprint.width > 1 || pose.footprint.depth > 1)
        {
            let mut first_block = None;
            for axis in [Axis::X, Axis::Y] {
                if !self.perpendicular_gt_one(pose, axis) {
                    continue;
                }
                let candidate = self.placement(pose, Some(axis));
                if candidate.fits() {
                    return self.end_check(pose, &candidate, true, explain);
                }
                if first_block.is_none() {
                    first_block = candidate.block;
                }
            }
            if let Some((reason, blockers)) = first_block {
                return EndCheck {
                    allowed: false,
                    reason: Some(reason),
                    blockers,
                    squeezed: false,
                    explain,
                };
            }
        }
        EndCheck {
            allowed: false,
            reason: Some(reason),
            blockers,
            squeezed: false,
            explain,
        }
    }

    /// Evaluate one adjacent step. Parity 0 is the default (first diagonal);
    /// multi-step callers use `verify_path` or the planner search.
    pub fn step(&self, from: &SpatialPose, to: &SpatialPose) -> StepResult {
        self.edge_at(from, to, 0, MoveKind::Voluntary)
    }

    pub(super) fn edge_at(
        &self,
        from: &SpatialPose,
        to: &SpatialPose,
        parity: u8,
        kind: MoveKind,
    ) -> StepResult {
        if from.validate().is_err() || to.validate().is_err() {
            return blocked_step(
                from,
                to,
                MoveBlock::InvalidPose,
                Vec::new(),
                "step-invalid-pose",
                "pose coordinates or footprint are invalid",
            );
        }
        if from.footprint != to.footprint || from.facing != to.facing {
            return blocked_step(
                from,
                to,
                MoveBlock::InvalidPose,
                Vec::new(),
                "step-pose-mismatch",
                "both poses must describe the same footprint and facing",
            );
        }
        let dx = to.cell.x.saturating_sub(from.cell.x);
        let dy = to.cell.y.saturating_sub(from.cell.y);
        if dx.abs() > 1 || dy.abs() > 1 || (dx == 0 && dy == 0) {
            return blocked_step(
                from,
                to,
                MoveBlock::NotAdjacent,
                Vec::new(),
                "step-not-adjacent",
                "movement edges connect adjacent cells only",
            );
        }
        let diagonal = dx != 0 && dy != 0;
        if diagonal && from.cell.z != to.cell.z {
            return blocked_step(
                from,
                to,
                MoveBlock::Height,
                Vec::new(),
                "step-diagonal-height",
                "diagonal edges cannot change the floor level; climb orthogonally",
            );
        }
        let axis = if diagonal {
            None
        } else if dx != 0 {
            Some(Axis::X)
        } else {
            Some(Axis::Y)
        };
        let refine = |placement: Placement| -> Placement {
            if diagonal
                && placement
                    .block
                    .as_ref()
                    .is_some_and(|(reason, _)| *reason == MoveBlock::Wall)
                && (from.footprint.width > 1 || from.footprint.depth > 1)
            {
                let (_, blockers) = placement.block.expect("wall block");
                return Placement {
                    cells: placement.cells,
                    squeezed: placement.squeezed,
                    block: Some((MoveBlock::TooNarrow, blockers)),
                };
            }
            placement
        };
        let source = refine(self.placement(from, axis));
        if let Some((reason, blockers)) = source.block {
            return blocked_step(
                from,
                to,
                reason,
                blockers,
                "step-source-footprint",
                "the mover's source footprint does not fit",
            );
        }
        let dest = refine(self.placement(to, axis));
        if let Some((reason, blockers)) = dest.block {
            return blocked_step(
                from,
                to,
                reason,
                blockers,
                "step-dest-footprint",
                "the destination footprint does not fit",
            );
        }
        let elevation_change = to.cell.z.saturating_sub(from.cell.z);
        if elevation_change > MAX_ELEVATION_STEP_FT {
            return blocked_step(
                from,
                to,
                MoveBlock::TooSteep,
                Vec::new(),
                "step-too-steep",
                format!("a {elevation_change} ft rise exceeds one climb step"),
            );
        }
        if elevation_change < -MAX_ELEVATION_STEP_FT {
            return blocked_step(
                from,
                to,
                MoveBlock::Drop,
                Vec::new(),
                "step-drop",
                format!("a {elevation_change} ft drop belongs to P4 falling"),
            );
        }

        let mut swept: BTreeMap<(i32, i32), BTreeSet<i32>> = BTreeMap::new();
        for &(x, y) in &source.cells {
            swept.entry((x, y)).or_default().insert(from.cell.z);
        }
        for &(x, y) in &dest.cells {
            swept.entry((x, y)).or_default().insert(to.cell.z);
        }
        if diagonal {
            let mids = [
                SpatialPose {
                    cell: CellPos {
                        x: from.cell.x.saturating_add(dx),
                        y: from.cell.y,
                        z: from.cell.z,
                    },
                    ..*from
                },
                SpatialPose {
                    cell: CellPos {
                        x: from.cell.x,
                        y: from.cell.y.saturating_add(dy),
                        z: from.cell.z,
                    },
                    ..*from
                },
            ];
            for mid in &mids {
                let placement = self.placement(mid, None);
                if let Some((reason, blockers)) = placement.block {
                    return blocked_step(
                        from,
                        to,
                        reason,
                        blockers,
                        "step-corner",
                        "a diagonal may not cross a blocked corner",
                    );
                }
                for (x, y) in self.full_cells(mid) {
                    swept.entry((x, y)).or_default().insert(from.cell.z);
                }
            }
        }

        let mut creature_space = false;
        let mut occupant_blockers = BTreeSet::new();
        for occupant in &self.occupants {
            if occupant.body.id == self.mover.id {
                continue;
            }
            let occupant_cells = occupant.body.cells();
            let swept_overlap = occupant_cells.iter().any(|occupant_cell| {
                swept
                    .get(&(occupant_cell.x, occupant_cell.y))
                    .is_some_and(|bands| {
                        bands.iter().any(|&base_z| {
                            vertical_overlap(
                                base_z,
                                self.mover.height_ft,
                                occupant_cell.z,
                                occupant.body.height_ft,
                            )
                        })
                    })
            });
            if !swept_overlap {
                continue;
            }
            if !self.may_pass_through(occupant) {
                occupant_blockers.insert(occupant.body.id.clone());
            }
            // Difficult Terrain applies when entering a creature's space, not
            // when leaving one. The swept volume above is the passage check.
            let enters = occupant_cells.iter().any(|occupant_cell| {
                dest.cells.iter().any(|&(x, y)| {
                    occupant_cell.x == x
                        && occupant_cell.y == y
                        && vertical_overlap(
                            to.cell.z,
                            self.mover.height_ft,
                            occupant_cell.z,
                            occupant.body.height_ft,
                        )
                })
            });
            if enters {
                creature_space = true;
            }
        }
        if !occupant_blockers.is_empty() {
            return blocked_step(
                from,
                to,
                MoveBlock::Occupied,
                occupant_blockers.into_iter().collect(),
                "step-occupied",
                "another creature's space is not passable for this mover",
            );
        }

        let mode = if elevation_change != 0 {
            MoveMode::Climb
        } else if self
            .map
            .cell(to.cell.x, to.cell.y)
            .is_some_and(|cell| cell.medium == MovementMedium::Water)
        {
            MoveMode::Swim
        } else {
            MoveMode::Walk
        };
        let dest_difficult = dest
            .cells
            .iter()
            .any(|&(x, y)| self.map.cell(x, y).is_some_and(|cell| cell.difficult));
        let squeezed = source.squeezed || dest.squeezed;
        let difficult = dest_difficult
            || creature_space
            || (squeezed && self.profile.squeeze == Squeeze::Edition2024);
        let climb_without_speed = mode == MoveMode::Climb && !self.capabilities.has_climb();
        let swim_without_speed = mode == MoveMode::Swim && !self.capabilities.has_swim();
        let terrain = TravelTerrain {
            difficult,
            narrow_opening: squeezed,
            climb_swim_crawl: climb_without_speed || swim_without_speed,
        };
        let (mut base, squares, ground_rule) = ground_distance(from, to, self.profile);
        if diagonal
            && parity == 1
            && self.profile.diagonal == Diagonal::FiveTenFive
            && self.profile.distance_3d == Distance3d::Chebyshev
        {
            base = base.saturating_add(FEET_PER_CELL);
        }
        let travel = travel_cost_from_base(base, squares, ground_rule, self.profile, terrain);
        if travel.blocked.is_some() {
            return blocked_step(
                from,
                to,
                MoveBlock::TooNarrow,
                Vec::new(),
                "step-too-narrow",
                "the profile forbids squeezing",
            );
        }
        let mut explain = travel.distance.explain.clone();
        if parity == 1
            && diagonal
            && self.profile.diagonal == Diagonal::FiveTenFive
            && self.profile.distance_3d == Distance3d::Chebyshev
        {
            explain.push(Explain::new(
                "travel-five-ten-five",
                "second consecutive diagonal costs 10 ft",
            ));
        }
        let edge = MovementEdge {
            from: *from,
            to: *to,
            cost_ft: travel.distance.feet,
            distance_ft: base,
            mode,
            diagonal,
            elevation_change_ft: elevation_change,
            difficult,
            narrow_opening: squeezed,
            creature_space,
            squeezed,
            triggers: self.triggers(from, to, kind, mode, elevation_change, squeezed),
        };
        StepResult {
            from: *from,
            to: *to,
            edge: Some(edge),
            blocked: None,
            blockers: Vec::new(),
            explain,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn triggers(
        &self,
        from: &SpatialPose,
        to: &SpatialPose,
        kind: MoveKind,
        mode: MoveMode,
        elevation_change: i32,
        squeezed: bool,
    ) -> Vec<MoveTrigger> {
        let mut triggers = vec![MoveTrigger::AreaEntry { at: to.cell }];
        if squeezed {
            triggers.push(MoveTrigger::Squeeze {
                at: to.cell,
                disadvantage: self.profile.squeeze == Squeeze::Edition2014,
            });
        }
        if mode == MoveMode::Climb {
            triggers.push(MoveTrigger::Climb {
                from: from.cell,
                to: to.cell,
                elevation_change_ft: elevation_change,
            });
        }
        if kind == MoveKind::Voluntary && !self.observers.is_empty() {
            let mover_from = self.body_at(from);
            let mover_to = self.body_at(to);
            for observer in &self.observers {
                let was =
                    can_reach_bodies(&observer.body, &mover_from, observer.reach_ft, self.profile)
                        .reachable;
                let now =
                    can_reach_bodies(&observer.body, &mover_to, observer.reach_ft, self.profile)
                        .reachable;
                if was && !now {
                    triggers.push(MoveTrigger::LeavesReach {
                        observer: observer.body.id.clone(),
                        from: from.cell,
                        to: to.cell,
                    });
                }
            }
        }
        triggers
    }
}
