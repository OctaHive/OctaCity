/** Closed preparation reasons shared by Run status and human-review explanations. */
export const preparationFailureMessages = {
  dependency_mismatch: 'factory.preparationDependencyMismatch',
  generated_contract_mismatch: 'factory.preparationContractMismatch',
  toolchain_unavailable: 'factory.preparationToolchainUnavailable',
  octa_source_unavailable: 'factory.octaLockMissing',
  api_export_failed: 'factory.apiExportFailed',
  source_preparation_rejected: 'factory.verificationSourceRejected',
  preparation_timed_out: 'factory.preparationTimedOut',
  workspace_exhausted: 'factory.preparationWorkspaceExhausted',
  check_execution_failed: 'factory.checkExecutionFailed',
  check_process_denied: 'factory.checkProcessDenied',
  check_timed_out: 'factory.checkTimedOut',
  check_output_limit_exceeded: 'factory.checkOutputLimitExceeded',
  check_dependency_unavailable: 'factory.checkDependencyUnavailable',
  check_browser_unavailable: 'factory.checkBrowserUnavailable',
  repository_check_plan_mismatch: 'factory.repositoryCheckPlanMismatch',
  assertion_result_missing: 'factory.assertionResultMissing',
} as const;
