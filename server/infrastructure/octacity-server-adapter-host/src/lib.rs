//! Verified adapter files and bounded one-operation process execution.
//!
//! Provider-specific registry manifests and wire protocols stay in their
//! owning adapters. This module owns the security-sensitive filesystem and
//! process mechanics that must remain identical for every hosted adapter.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

mod child_output;
mod process;
mod registry;

pub use child_output::{PROCESS_CLEANUP_TIMEOUT, wait_and_drain_child_output};
pub use process::{
  HostError, HostFailureClass, OperationBudget, ProcessDispatchGate, ProcessFrameDispatch, ProcessRequest,
  cancel_request_id, classify_host_telemetry, execute_process, execute_process_with_budget,
  execute_process_with_response_recovery,
};
pub use registry::{
  AdapterRegistry, MAX_EXECUTABLE_BYTES, RegistryAdapter, RegistryError, VerifiedExecutable, load_verified_adapter,
  verify_installed_program,
};
