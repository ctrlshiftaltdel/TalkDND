//! Spatial rules seam: zone graphs and 5-ft grids behind one [`Space`] trait.
//!
//! Every engine rule that depends on where creatures are goes through this
//! module: range/reach, cover, light, movement routes, opportunity attacks and
//! area effects. Zone scenes use [`ZoneGraph`], grid scenes [`GridSpace`].

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap, HashMap};
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::content::schema::{ClimbSpec, Cover, Light, Scene, SceneMode, Size, Speed};

// Domain submodules. Public items are re-exported so every `crate::space::X`
// path that existed on the single-file module is unchanged.
mod flight;
mod geometry;
mod grid;
mod movement;
mod query;

pub use flight::*;
pub use geometry::*;
pub use grid::*;
pub use movement::*;
pub use query::*;
