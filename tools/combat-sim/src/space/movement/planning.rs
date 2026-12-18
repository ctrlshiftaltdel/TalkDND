use super::super::*;
use super::*;

impl<'a> MovementPlanner<'a> {
    fn search(
        &self,
        goal: Option<&SpatialPose>,
        budget_ft: Option<i32>,
        use_heuristic: bool,
    ) -> SearchResult {
        let start = self.mover.pose;
        let start_key = (start.cell, 0u8);
        let mut nodes = BTreeMap::new();
        nodes.insert(
            start_key,
            ReachNode {
                cost_ft: 0,
                parity: 0,
                parent: None,
                edge: None,
            },
        );
        let mut best: BTreeMap<(CellPos, u8), i32> = BTreeMap::new();
        best.insert(start_key, 0);
        let mut open = BinaryHeap::new();
        let start_h = if use_heuristic {
            goal.map_or(0, |goal| movement_heuristic(&start, goal, self.profile))
        } else {
            0
        };
        open.push(Reverse((
            start_h,
            0i32,
            start.cell.x,
            start.cell.y,
            start.cell.z,
            0u8,
        )));
        let mut expanded = 0usize;
        let mut goal_key = None;
        let mut goal_blocks: BTreeMap<MoveBlock, BTreeSet<String>> = BTreeMap::new();
        let mut frontier_blocks: BTreeMap<(u32, MoveBlock), BTreeSet<String>> = BTreeMap::new();

        while let Some(Reverse((_f, cost, x, y, z, parity))) = open.pop() {
            let key = (CellPos { x, y, z }, parity);
            if best.get(&key).copied() != Some(cost) {
                continue;
            }
            if goal.is_some_and(|goal| goal.cell == key.0) {
                goal_key = Some(key);
                break;
            }
            expanded = expanded.saturating_add(1);
            let from = self.pose_at(key.0);
            for (dx, dy) in MOVE_DIRECTIONS {
                let nx = x.saturating_add(dx);
                let ny = y.saturating_add(dy);
                let nz = self.map.cell(nx, ny).map_or(z, |cell| cell.elevation_ft);
                let to = self.pose_at(CellPos {
                    x: nx,
                    y: ny,
                    z: nz,
                });
                let result = self.edge_at(&from, &to, parity, MoveKind::Voluntary);
                if let Some(reason) = result.blocked {
                    if let Some(goal) = goal {
                        let distance = chebyshev(CellPos { x: nx, y: ny, z: 0 }, goal.cell);
                        frontier_blocks
                            .entry((distance, reason))
                            .or_default()
                            .extend(result.blockers.iter().cloned());
                        if nx == goal.cell.x && ny == goal.cell.y && nz == goal.cell.z {
                            goal_blocks
                                .entry(reason)
                                .or_default()
                                .extend(result.blockers);
                        }
                    }
                    continue;
                }
                let edge = result.edge.expect("an allowed step carries an edge");
                let new_parity = if edge.diagonal { 1 - parity } else { parity };
                let new_cost = cost.saturating_add(edge.cost_ft);
                if let Some(limit) = budget_ft {
                    if new_cost > limit {
                        continue;
                    }
                }
                let new_key = (to.cell, new_parity);
                if new_cost < best.get(&new_key).copied().unwrap_or(i32::MAX) {
                    best.insert(new_key, new_cost);
                    nodes.insert(
                        new_key,
                        ReachNode {
                            cost_ft: new_cost,
                            parity: new_parity,
                            parent: Some(key),
                            edge: Some(edge),
                        },
                    );
                    let heuristic = if use_heuristic {
                        goal.map_or(0, |goal| movement_heuristic(&to, goal, self.profile))
                    } else {
                        0
                    };
                    open.push(Reverse((
                        new_cost.saturating_add(heuristic),
                        new_cost,
                        nx,
                        ny,
                        nz,
                        new_parity,
                    )));
                }
            }
        }

        SearchResult {
            nodes,
            goal_key,
            expanded,
            goal_blocks,
            frontier_blocks,
        }
    }

    fn unreachable_reason(&self, search: &SearchResult) -> (MoveBlock, Vec<String>) {
        if let Some((reason, blockers)) = search.goal_blocks.iter().next() {
            return (*reason, blockers.iter().cloned().collect());
        }
        if let Some(((_, reason), blockers)) = search.frontier_blocks.iter().next() {
            return (*reason, blockers.iter().cloned().collect());
        }
        (MoveBlock::NoPath, Vec::new())
    }

    /// Shortest movement cost to every pose within `budget_ft`, with parent
    /// data for path reconstruction. This is the Dijkstra half of the seam.
    pub fn reachable(&self, budget_ft: i32) -> Result<ReachableSet, SpatialError> {
        if budget_ft < 0 {
            return Err(SpatialError::InvalidBudget { budget_ft });
        }
        let start = self.can_end_at(&self.mover.pose);
        if !start.allowed {
            return Ok(ReachableSet {
                start: self.mover.pose,
                budget_ft,
                entries: Vec::new(),
                start_blocked: Some(start.reason.unwrap_or(MoveBlock::NoPath)),
                blockers: start.blockers,
                explain: vec![
                    Explain::new("reachable-dijkstra", "start pose is blocked"),
                    Explain::new(
                        "reachable-start",
                        format!("start reason {:?}", start.reason),
                    ),
                ],
                nodes: BTreeMap::new(),
            });
        }
        let search = self.search(None, Some(budget_ft), false);
        let mut best_by_cell: BTreeMap<CellPos, (u8, i32)> = BTreeMap::new();
        for (&(cell, parity), node) in &search.nodes {
            let entry = best_by_cell.entry(cell).or_insert((parity, node.cost_ft));
            if node.cost_ft < entry.1 || (node.cost_ft == entry.1 && parity < entry.0) {
                *entry = (parity, node.cost_ft);
            }
        }
        let mut entries = Vec::with_capacity(best_by_cell.len());
        for (cell, (parity, cost_ft)) in best_by_cell {
            let pose = self.pose_at(cell);
            let end = self.can_end_at(&pose);
            entries.push(ReachEntry {
                pose,
                cost_ft,
                diagonals_parity: parity,
                end_allowed: end.allowed,
                squeezed: !self.full_fits(&pose),
            });
        }
        entries.sort_by_key(|entry| {
            (
                entry.cost_ft,
                entry.pose.cell.x,
                entry.pose.cell.y,
                entry.pose.cell.z,
                entry.diagonals_parity,
            )
        });
        let explain = vec![
            Explain::new("reachable-dijkstra", "budget-limited reachable set"),
            Explain::new("reachable-budget", format!("{budget_ft} ft speed budget")),
            Explain::new("reachable-count", format!("{} poses", entries.len())),
        ];
        Ok(ReachableSet {
            start: self.mover.pose,
            budget_ft,
            entries,
            start_blocked: None,
            blockers: Vec::new(),
            explain,
            nodes: search.nodes,
        })
    }

    /// Targeted path query. `Auto` uses A* when `astar_heuristic_is_admissible`
    /// proves the heuristic, otherwise it falls back to Dijkstra.
    pub fn path(&self, goal: &SpatialPose, budget_ft: i32) -> Result<PathPlan, SpatialError> {
        self.path_with_algorithm(goal, budget_ft, PathAlgorithm::Auto)
    }

    pub fn path_with_algorithm(
        &self,
        goal: &SpatialPose,
        budget_ft: i32,
        requested: PathAlgorithm,
    ) -> Result<PathPlan, SpatialError> {
        if budget_ft < 0 {
            return Err(SpatialError::InvalidBudget { budget_ft });
        }
        goal.validate()?;
        if goal.footprint != self.mover.pose.footprint || goal.facing != self.mover.pose.facing {
            return Err(SpatialError::PoseMismatch {
                expected: self.mover.pose.footprint,
                actual: goal.footprint,
            });
        }
        let (algorithm, use_heuristic) = match requested {
            PathAlgorithm::Dijkstra => (PathAlgorithm::Dijkstra, false),
            PathAlgorithm::Auto | PathAlgorithm::AStar => {
                if astar_heuristic_is_admissible(self.profile) {
                    (PathAlgorithm::AStar, true)
                } else {
                    (PathAlgorithm::Dijkstra, false)
                }
            }
        };
        let base_explain = vec![
            Explain::new("path-request", format!("budget {budget_ft} ft")),
            Explain::new("path-algorithm", format!("{algorithm:?}")),
        ];
        let start_check = self.can_end_at(&self.mover.pose);
        if !start_check.allowed {
            return Ok(PathPlan {
                start: self.mover.pose,
                goal: *goal,
                budget_ft,
                kind: MoveKind::Voluntary,
                algorithm,
                outcome: PlanOutcome::Unreachable {
                    reason: start_check.reason.unwrap_or(MoveBlock::NoPath),
                    blockers: start_check.blockers,
                },
                nodes_expanded: 0,
                explain: base_explain,
            });
        }
        if goal.cell == self.mover.pose.cell {
            return Ok(PathPlan {
                start: self.mover.pose,
                goal: *goal,
                budget_ft,
                kind: MoveKind::Voluntary,
                algorithm,
                outcome: PlanOutcome::Reached(MovementPath {
                    start: self.mover.pose,
                    goal: *goal,
                    steps: Vec::new(),
                    total_cost_ft: 0,
                    kind: MoveKind::Voluntary,
                    explain: vec![Explain::new("path-empty", "already at the goal")],
                }),
                nodes_expanded: 0,
                explain: base_explain,
            });
        }
        let goal_check = self.can_end_at(goal);
        if !goal_check.allowed {
            return Ok(PathPlan {
                start: self.mover.pose,
                goal: *goal,
                budget_ft,
                kind: MoveKind::Voluntary,
                algorithm,
                outcome: PlanOutcome::Unreachable {
                    reason: goal_check.reason.unwrap_or(MoveBlock::NoPath),
                    blockers: goal_check.blockers,
                },
                nodes_expanded: 0,
                explain: base_explain,
            });
        }
        let search = self.search(Some(goal), None, use_heuristic);
        let Some(goal_key) = search.goal_key else {
            let (reason, blockers) = self.unreachable_reason(&search);
            let mut explain = base_explain;
            explain.push(Explain::new("path-unreachable", reason.as_str()));
            return Ok(PathPlan {
                start: self.mover.pose,
                goal: *goal,
                budget_ft,
                kind: MoveKind::Voluntary,
                algorithm,
                outcome: PlanOutcome::Unreachable { reason, blockers },
                nodes_expanded: search.expanded,
                explain,
            });
        };
        let path = reconstruct_path(
            &search.nodes,
            goal_key,
            self.mover.pose,
            *goal,
            MoveKind::Voluntary,
        );
        let outcome = if path.total_cost_ft <= budget_ft {
            PlanOutcome::Reached(path)
        } else {
            PlanOutcome::OverBudget(path)
        };
        let mut explain = base_explain;
        explain.push(Explain::new(
            "path-expanded",
            format!("{} nodes", search.expanded),
        ));
        Ok(PathPlan {
            start: self.mover.pose,
            goal: *goal,
            budget_ft,
            kind: MoveKind::Voluntary,
            algorithm,
            outcome,
            nodes_expanded: search.expanded,
            explain,
        })
    }

    /// Re-check a planned path against the planner's current map, occupants and
    /// capabilities. This is the per-step gate P5 must run before execution.
    pub fn verify_path(&self, path: &MovementPath, budget_ft: i32) -> PathCheck {
        let mut explain = vec![Explain::new(
            "verify-path",
            format!("{} planned steps", path.steps.len()),
        )];
        if path.start != self.mover.pose {
            explain.push(Explain::new(
                "verify-start",
                "the path does not start at the mover's current pose",
            ));
            return PathCheck {
                verdict: PathVerdict::Blocked {
                    step_index: 0,
                    reason: MoveBlock::NotAdjacent,
                    blockers: Vec::new(),
                },
                checked_steps: 0,
                explain,
            };
        }
        let mut previous = path.start;
        let mut parity = 0u8;
        let mut total = 0i32;
        for (index, step) in path.steps.iter().enumerate() {
            if step.from != previous {
                explain.push(Explain::new(
                    "verify-chain",
                    "the path steps do not chain from the start pose",
                ));
                return PathCheck {
                    verdict: PathVerdict::Blocked {
                        step_index: index,
                        reason: MoveBlock::NotAdjacent,
                        blockers: Vec::new(),
                    },
                    checked_steps: index + 1,
                    explain,
                };
            }
            let result = self.edge_at(&step.from, &step.to, parity, MoveKind::Voluntary);
            if let Some(reason) = result.blocked {
                explain.push(Explain::new("verify-blocked", reason.as_str()));
                return PathCheck {
                    verdict: PathVerdict::Blocked {
                        step_index: index,
                        reason,
                        blockers: result.blockers,
                    },
                    checked_steps: index + 1,
                    explain,
                };
            }
            let edge = result.edge.expect("an allowed verification step");
            if edge.cost_ft != step.cost_ft {
                explain.push(Explain::new(
                    "verify-cost",
                    format!(
                        "step {index} cost changed from {} to {}",
                        step.cost_ft, edge.cost_ft
                    ),
                ));
                return PathCheck {
                    verdict: PathVerdict::CostChanged {
                        step_index: index,
                        planned_cost_ft: step.cost_ft,
                        actual_cost_ft: edge.cost_ft,
                    },
                    checked_steps: index + 1,
                    explain,
                };
            }
            parity = if edge.diagonal { 1 - parity } else { parity };
            total = total.saturating_add(edge.cost_ft);
            previous = step.to;
        }
        if previous != path.goal {
            explain.push(Explain::new(
                "verify-goal-chain",
                "the last step does not end at the path goal",
            ));
            return PathCheck {
                verdict: PathVerdict::Blocked {
                    step_index: path.steps.len().saturating_sub(1),
                    reason: MoveBlock::NotAdjacent,
                    blockers: Vec::new(),
                },
                checked_steps: path.steps.len(),
                explain,
            };
        }
        let end = self.can_end_at(&path.goal);
        if !end.allowed {
            explain.push(Explain::new(
                "verify-end",
                "the goal is no longer a legal end position",
            ));
            return PathCheck {
                verdict: PathVerdict::Blocked {
                    step_index: path.steps.len().saturating_sub(1),
                    reason: end.reason.unwrap_or(MoveBlock::EndOccupied),
                    blockers: end.blockers,
                },
                checked_steps: path.steps.len(),
                explain,
            };
        }
        if total > budget_ft {
            explain.push(Explain::new(
                "verify-budget",
                format!("{total} ft exceeds the {budget_ft} ft budget"),
            ));
            return PathCheck {
                verdict: PathVerdict::OverBudget {
                    total_cost_ft: total,
                },
                checked_steps: path.steps.len(),
                explain,
            };
        }
        explain.push(Explain::new("verify-ok", "every step still matches"));
        PathCheck {
            verdict: PathVerdict::Valid,
            checked_steps: path.steps.len(),
            explain,
        }
    }

    /// Straight-line forced movement. It never spends Speed and never emits a
    /// `LeavesReach` trigger; area-entry triggers stay for the engine.
    pub fn forced_move(
        &self,
        direction: (i32, i32),
        distance_ft: i32,
    ) -> Result<ForcedMovePlan, SpatialError> {
        let (dx, dy) = direction;
        if dx.unsigned_abs() > 1 || dy.unsigned_abs() > 1 || (dx == 0 && dy == 0) {
            return Err(SpatialError::InvalidDirection { dx, dy });
        }
        if distance_ft < 0 {
            return Err(SpatialError::InvalidDistance { distance_ft });
        }
        let start = self.mover.pose;
        let mut explain = vec![
            Explain::new(
                "forced-movement",
                "forced movement: no Speed, no opportunity attack",
            ),
            Explain::new("forced-distance", format!("{distance_ft} ft")),
        ];
        let start_check = self.can_end_at(&start);
        if !start_check.allowed {
            return Ok(ForcedMovePlan {
                start,
                direction,
                distance_ft,
                steps: Vec::new(),
                moved_ft: 0,
                stopped_by: start_check.reason,
                rules: MoveKind::Forced.rules(),
                explain,
            });
        }
        let mut steps = Vec::new();
        let mut moved = 0;
        let mut current = start;
        let mut stopped_by = None;
        let mut legal_steps = 0usize;
        let mut legal_moved = 0i32;
        while moved < distance_ft {
            let nx = current.cell.x.saturating_add(dx);
            let ny = current.cell.y.saturating_add(dy);
            let nz = self
                .map
                .cell(nx, ny)
                .map_or(current.cell.z, |cell| cell.elevation_ft);
            let next = self.pose_at(CellPos {
                x: nx,
                y: ny,
                z: nz,
            });
            let result = self.edge_at(&current, &next, 0, MoveKind::Forced);
            let Some(edge) = result.edge else {
                stopped_by = result.blocked;
                explain.push(Explain::new(
                    "forced-stop",
                    format!(
                        "blocked: {}",
                        result.blocked.map_or("unknown", MoveBlock::as_str)
                    ),
                ));
                break;
            };
            let remaining = distance_ft.saturating_sub(moved);
            if edge.distance_ft > remaining {
                explain.push(Explain::new(
                    "forced-partial",
                    "remaining distance is shorter than one grid step",
                ));
                break;
            }
            let end = self.can_end_at(&next);
            if !end.allowed {
                let after_cell = CellPos {
                    x: nx.saturating_add(dx),
                    y: ny.saturating_add(dy),
                    z: self
                        .map
                        .cell(nx.saturating_add(dx), ny.saturating_add(dy))
                        .map_or(nz, |cell| cell.elevation_ft),
                };
                let after = self.pose_at(after_cell);
                let transit_possible = remaining > edge.distance_ft
                    && self
                        .edge_at(&next, &after, 0, MoveKind::Forced)
                        .edge
                        .is_some();
                if !transit_possible {
                    stopped_by = end.reason.or(Some(MoveBlock::EndOccupied));
                    explain.push(Explain::new(
                        "forced-end",
                        "the pushed body cannot end in the next space",
                    ));
                    break;
                }
            } else {
                legal_steps = steps.len() + 1;
                legal_moved = moved.saturating_add(edge.distance_ft);
            }
            moved = moved.saturating_add(edge.distance_ft);
            steps.push(edge);
            current = next;
        }
        if !self.can_end_at(&current).allowed {
            steps.truncate(legal_steps);
            moved = legal_moved;
            stopped_by = stopped_by.or(Some(MoveBlock::EndOccupied));
            explain.push(Explain::new(
                "forced-truncate",
                "forced movement stops at the last legal end before an occupied space",
            ));
        }
        Ok(ForcedMovePlan {
            start,
            direction,
            distance_ft,
            steps,
            moved_ft: moved,
            stopped_by,
            rules: MoveKind::Forced.rules(),
            explain,
        })
    }
}
