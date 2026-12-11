//! Shared helpers for the fuzz targets.
//!
//! The targets deliberately take raw bytes: a fuzzer should reach the parser
//! with the same bytes the browser or a file could hand it, not with a
//! pre-validated string.
