//! The MCP tool layer over the AT-SPI2 desktop session, as a library so an embedder (for example a
//! sandbox Computer's host process) can serve it for one Computer (`tools::Toolbox::for_bus`)
//! instead of the local desktop. The `atspi-kbm-mcp` binary is a thin stdio wrapper around it.
pub mod protocol;
pub mod tools;
