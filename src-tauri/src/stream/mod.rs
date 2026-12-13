//! Streaming P2P sem ocupar disco: sessão librqbit própria, RAM ou temporário
//! esparso, servidor HTTP local e limite de velocidade adaptativo.

pub mod engine;
pub mod memory_storage;
pub mod pack;
pub mod server;
pub mod throttle;
