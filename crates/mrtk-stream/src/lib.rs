//! mrtk-stream: stream infrastructure.
//!
//! Current scope: HTTP chunked-transfer helpers, NTRIP client/server protocol
//! fragments, serial streams, tagged/plain file replay, time synchronisation,
//! and the core stream state machine. TCP/UDP networking, the stream-server
//! layer, stream conversion, and real FTP/HTTP download machinery remain
//! incomplete; FTP support is currently path/state scaffolding only.
pub mod chunk;
pub mod ntrip;
pub mod ntripc;
pub mod stream;

pub mod replay;
pub mod serial;
