mod issue_fields;
pub use issue_fields::{FlowIssueFieldBaseline, FlowIssueFieldWrite, IssueFieldForm, IssueFieldTarget, IssueFormField};
mod discovery;
pub use discovery::{FactoryPrUpdateVerification, FlowDiscoveryFacts, FlowDiscoveryKind};
mod rejection;
mod stop;
pub use rejection::{FactoryPublicationPhase, FactoryPublicationPreparationFailure, FlowResultRejection};
pub use stop::{
  CredentialCheckFailure, EnvironmentPreparationFailure, FlowNodeStop, FlowNodeStopReason, FlowPreparationFailure,
};
mod action;
mod template;
mod template_manifest;
pub use template::{
  FlowDefinitionTemplate, FlowTemplateDeliverableBinding, FlowTemplateDeliverablePolicy, FlowTemplateNode,
  FlowTemplateOutcome, FlowTemplateSchema, PublishedFlowTemplate,
};
mod profile_override;
mod profile_selection;
mod profile_selection_record;
mod profile_signal;
pub use profile_override::{FlowProfileAdmissionOverride, FlowProfileAdmissionOverrides, FlowStageAddress};
pub use profile_selection::{
  FlowProfileCandidate, FlowProfileSelectionBinding, FlowProfileSelectionFailure, FlowProfileSelectionPolicy,
  FlowProfileSelectionRule,
};
pub use profile_selection_record::{
  FlowProfileRuleOutcome, FlowProfileSelectionError, FlowProfileSelectionRecord, FlowProfileSelectionRecovery,
};
pub use profile_signal::FlowProfileSelectionSignal;
mod build;
mod execution_resolution;
pub use execution_resolution::{FlowEnvironmentPin, FlowExecutionBinding};
mod build_execution;
mod build_intent;
pub use build_execution::FlowBuildExecution;
mod build_provenance;
pub use build_intent::FlowBuildIntent;
pub use build_provenance::{FlowBuildProvenance, FlowVerifiedBuildData, FlowVerifiedBuildOutput};
mod data;
mod gate;
mod human;
pub use human::{FlowHumanDisposition, FlowHumanGateBinding, FlowHumanOperation};
mod predicate;
pub use predicate::{
  FlowComparison, FlowGateProgram, FlowGateRule, FlowOperand, FlowPredicate, FlowPredicateFailure, FlowQuantifier,
  MAX_FLOW_POINTER_BYTES,
};
mod incoming;
mod input;
pub use incoming::{FlowIncomingData, FlowIncomingIssueSnapshot, FlowIncomingPredecessor};
mod journal;
pub use journal::FlowDataHistory;
mod code;
mod context_binding;
pub use code::{
  FlowCodeBinding, FlowCodePin, FlowCodeRevision, FlowCodeScope, FlowCodeSelection, FlowCodeSource, FlowCodeSources,
  FlowCodeViolation, MAX_FLOW_CODE_SOURCES,
};
mod process;
pub use process::{FlowProcessDocument, FlowProcessInputs};
mod input_binding;
pub use context_binding::{FlowContextBinding, FlowContextSelection, FlowContextSourceObservation};
pub use input_binding::{FlowInputBinding, FlowInputSource, FlowRecordView, MAX_FLOW_INPUT_BINDING_BYTES};
mod mapping;
pub use mapping::{FlowDataMapping, FlowValueMapping, MAX_FLOW_MAPPING_BYTES};
mod record;
pub use action::{
  FactoryPublicationRejection, FlowActionBinding, MAX_FLOW_ACTION_PARAMETER_BYTES, PUBLISH_CANDIDATE_ACTION,
};
pub use build::{
  AssertionComparison, AssertionFailure, CommandClassResult, CommandPreparationFailure, FlowBuildBinding,
  FlowBuildProfile, MAX_ASSERTION_INTEGER, MAX_ASSERTIONS_PER_CLASS, RepositoryCheckFailure,
  RepositoryCheckFailureReason, RepositoryTargetResult,
};
pub use data::{
  FlowDataSchema, FlowFieldSchema, FlowPayload, FlowValueSchema, MAX_FLOW_DATA_BYTES, MAX_FLOW_DATA_SCHEMAS,
  MAX_FLOW_SCHEMA_BYTES, MAX_FLOW_SCHEMA_DEPTH, MAX_FLOW_SCHEMA_ENTRIES, MAX_FLOW_SCHEMA_ITEMS,
  MAX_FLOW_VARIANT_NAME_BYTES, PR_REWORK_CODER_FEEDBACK,
};
pub use gate::{FlowGateBinding, MAX_FLOW_GATE_PARAMETER_BYTES};
pub use input::{FlowInputPreparation, FlowNodeCode, FlowNodeInput, FlowRecordReference};
pub use record::{FlowNodeRecord, FlowRecordObservation};
mod contract;
mod issue_presentation;
mod issue_slots;
pub use issue_presentation::{
  FlowIssueOutcomeLocation, FlowIssuePresentation, FlowIssuePresentationViolation, FlowIssueReferenceBinding,
  FlowIssueReferenceKind, FlowIssueSlot, FlowIssueSlotConflict, ISSUE_OUTCOME_DUPLICATE_COVERAGE,
  ISSUE_OUTCOME_REVIEW_VERDICTS, ISSUE_OUTCOME_TRIAGE_DECISIONS, MAX_ISSUE_OUTCOME_CONCLUSION_BYTES,
  MAX_ISSUE_OUTCOME_REFERENCES, MAX_ISSUE_OUTCOME_TITLE_BYTES, flow_issue_builtin_contracts,
};
mod definition;
mod history;
mod interpreter;
mod progress;
pub use progress::FlowProgress;
mod runtime;
mod validation;

pub use contract::{
  FlowAdmissionLimits, FlowContextProjection, FlowDataProjection, FlowExecutionPolicy, FlowOutcomeDefinition,
  FlowOutcomeKind, FlowTerminalDefinition, FlowTransition, FlowTransitionTarget, MAX_FLOW_CONTEXT_SELECTIONS,
  MAX_FLOW_EXPANDED_NODES, MAX_FLOW_FAN_OUT, MAX_FLOW_NESTING_DEPTH, MAX_FLOW_REPEAT_COUNT,
};
pub use definition::{
  FlowDefinition, FlowDefinitionInput, FlowDefinitionRef, FlowNodeDefinition, FlowNodeDefinitionInput,
  MAX_FLOW_DEFINITION_CLOSURE, MAX_FLOW_DEFINITION_EDGES, MAX_FLOW_DEFINITION_NODES, PinnedFlowDefinitionClosure,
};
pub use history::{FlowRuntimeHistory, validate_flow_runtime_history};
pub use interpreter::{FlowDirective, FlowDirectiveInputs, FlowInterpreter};
pub use runtime::{
  AdmittedFlow, FlowRun, FlowRunParent, NodeAttempt, NodeAttemptCompletion, NodeAttemptCompletionInput,
  NodeAttemptInput, NodeExecutionIdentity, WorkflowCycle,
};
pub use validation::ValidatedFlowDefinitionClosure;

pub(crate) use runtime::validate_data_catalogue;

pub use input_binding::FlowInputRead;
