//! Multi-instance coordination via named pipes.
//!
//! Coordinates multiple bot instances running on different profiles using
//! Windows named pipes for IPC.

//#![warn(missing_docs)]

pub mod manager;
pub mod protocol;

pub use manager::InstanceManager;
pub use protocol::InstanceCommand;

#[cfg(test)]
mod tests {
    #[test]
    fn it_works() {
        assert_eq!(2 + 2, 4);
    }
}
