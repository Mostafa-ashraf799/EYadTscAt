//! EYadTscAt core: split a job, run it on several workers, verify, merge.
//! No third-party crates. The EYabT network layer lives in `net/`.
pub mod coordinator;
pub mod dashboard;
pub mod engine;
pub mod hub;
pub mod invite;
pub mod journal;
pub mod ledger;
pub mod limits;
pub mod market;
pub mod proto;
pub mod sched;
pub mod task;
pub mod transport;
pub mod worker;
