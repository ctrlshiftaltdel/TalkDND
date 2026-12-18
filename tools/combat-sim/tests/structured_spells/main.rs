//! Consolidated Wave B3–B15 structured spell integration tests.
//!
//! Consolidating the 20 wave binaries into a single integration test
//! binary with a shared `OnceLock<ContentRegistry>` cache avoids 19 extra
//! link steps and hundreds of redundant SRD pack parses while keeping
//! every test function and assertion intact.

mod common;

mod b10;
mod b11;
mod b12;
mod b13;
mod b14;
mod b15;
mod b3a;
mod b3b1;
mod b3b2;
mod b3c;
mod b3d;
mod b4a;
mod b4b;
mod b5a;
mod b5b;
mod b5c;
mod b6;
mod b7;
mod b8;
mod b9;
mod j2_1;
