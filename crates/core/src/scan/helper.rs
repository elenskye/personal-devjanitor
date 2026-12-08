//! The elevated scan helper: the same exe started as `devjanitor.exe --scan-helper <pipe name>` through
//! UAC. The UI creates the named pipe (local clients only, first instance), starts the helper, and
//! sends it requests; the helper only reads a volume's $MFT and streams entries back. It takes no
//! paths but a drive letter, and never writes or deletes.
//!
//! Wire format (both ends in this module, tested off Windows over in-memory buffers): length-prefixed
//! frames, little-endian, see `Frame`.

pub const HELPER_ARG: &str = "--scan-helper";
