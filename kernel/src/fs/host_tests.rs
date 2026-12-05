//! Standalone host harness for the real ext4 driver and its pure parsers.
#![allow(dead_code)] // Production-only mount entry points are excluded by cfg(test).

#[path = "superblock.rs"]
mod superblock;
#[path = "extent.rs"]
mod extent;
#[path = "ext4.rs"]
mod ext4;
