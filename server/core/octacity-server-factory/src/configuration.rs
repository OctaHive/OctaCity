use std::{
  collections::{BTreeMap, HashSet},
  fmt,
  str::FromStr,
};

use octacity_server_domain::{BuildConfigurationId, BuildConfigurationVersion, ProjectId};
use serde::{Deserialize, Serialize};

use crate::{
  BudgetLimit, DecisionSignalFallback, DecisionSignalMode, DecisionSignalPurpose, DecisionSignalRouteSet,
  FactoryChoiceKind, FactoryConfigurationId, FactoryConfigurationRef, FactoryConfigurationVersion, FactoryDigest,
  FactoryError, FactoryKey, MAX_CRITERION_PACKS, MAX_EVALUATORS,
};

/// Maximum number of aliases accepted in one configuration choice category.
pub const MAX_CONFIGURATION_CHOICES_PER_KIND: usize = 256;
/// Maximum concurrently admitted runs under one Factory Configuration.
pub const MAX_FACTORY_ACTIVE_RUNS: u32 = 10_000;
/// Maximum concurrently active node attempts under one Factory Configuration.
pub const MAX_FACTORY_ACTIVE_NODES: u32 = 1_000;
const MAX_FACTORY_CONFIGURATION_DOCUMENT_BYTES: usize = 1024 * 1024;
// Reserve room for the reference, both policies, budgets and flags. The boundary
// test uses the largest supported Configuration fields to guard this reserve.
const FACTORY_CONFIGURATION_ENVELOPE_RESERVE_BYTES: usize = 2 * 1024;
pub(crate) const MAX_FACTORY_FLOW_DOCUMENT_BYTES: usize =
  MAX_FACTORY_CONFIGURATION_DOCUMENT_BYTES - FACTORY_CONFIGURATION_ENVELOPE_RESERVE_BYTES;

/// Exact immutable identity selected from a configuration choice catalog.
#[derive(Clone, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ImmutableReference {
  identity: FactoryKey,
  version: FactoryKey,
  digest: FactoryDigest,
}

impl ImmutableReference {
  /// Constructs a versioned, content-addressed reference.
  #[must_use]
  pub const fn new(identity: FactoryKey, version: FactoryKey, digest: FactoryDigest) -> Self {
    Self {
      identity,
      version,
      digest,
    }
  }

  /// Returns the provider-neutral logical identity.
  #[must_use]
  pub const fn identity(&self) -> &FactoryKey {
    &self.identity
  }

  /// Returns the exact immutable version selected at publication.
  #[must_use]
  pub const fn version(&self) -> &FactoryKey {
    &self.version
  }

  /// Returns the exact definition or capability digest.
  #[must_use]
  pub const fn digest(&self) -> FactoryDigest {
    self.digest
  }
}

/// Exact Project-owned Build Configuration version used by a Factory stage.
#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BuildConfigurationRef {
  id: BuildConfigurationId,
  version: BuildConfigurationVersion,
  project_id: ProjectId,
  definition_digest: FactoryDigest,
}

impl BuildConfigurationRef {
  /// Constructs an exact Build Configuration reference.
  #[must_use]
  pub const fn new(
    id: BuildConfigurationId,
    version: BuildConfigurationVersion,
    project_id: ProjectId,
    definition_digest: FactoryDigest,
  ) -> Self {
    Self {
      id,
      version,
      project_id,
      definition_digest,
    }
  }

  /// Returns the stable Build Configuration identity.
  #[must_use]
  pub const fn id(&self) -> BuildConfigurationId {
    self.id
  }

  /// Returns the exact immutable Build Configuration version.
  #[must_use]
  pub const fn version(&self) -> BuildConfigurationVersion {
    self.version
  }

  /// Returns the owning Project.
  #[must_use]
  pub const fn project_id(&self) -> ProjectId {
    self.project_id
  }

  /// Returns the exact Build Configuration definition digest.
  #[must_use]
  pub const fn definition_digest(&self) -> FactoryDigest {
    self.definition_digest
  }
}

/// One typed alias for an exact immutable configuration reference.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FactoryReferenceChoice {
  /// Reference category resolved by the configuration field.
  pub kind: FactoryChoiceKind,
  /// Stable operator-facing alias scoped to the category.
  pub alias: FactoryKey,
  /// Exact versioned identity selected by the alias.
  pub reference: ImmutableReference,
}

/// Project-scoped selectable alias; identical names in other Projects grant no access.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct FactoryChoiceIdentity {
  /// Owning Project.
  pub project_id: ProjectId,
  /// Closed technical reference category.
  pub kind: FactoryChoiceKind,
  /// Operator-facing alias within this Project and category.
  pub alias: FactoryKey,
}

impl fmt::Display for FactoryChoiceIdentity {
  fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(formatter, "{}:{}:{}", self.project_id, self.kind.as_str(), self.alias)
  }
}

impl FromStr for FactoryChoiceIdentity {
  type Err = FactoryError;

  fn from_str(value: &str) -> Result<Self, Self::Err> {
    let invalid = || FactoryError::InvalidConfiguration {
      field: "configuration choice identity",
    };
    let mut parts = value.split(':');
    let (Some(project), Some(kind), Some(alias), None) = (parts.next(), parts.next(), parts.next(), parts.next())
    else {
      return Err(invalid());
    };
    let identity = Self {
      project_id: project.parse().map_err(|_| invalid())?,
      kind: serde_json::from_value(serde_json::Value::String(kind.to_owned())).map_err(|_| invalid())?,
      alias: alias.parse()?,
    };
    if identity.to_string() != value {
      return Err(invalid());
    }
    Ok(identity)
  }
}

/// Bounded aliases and exact authorized identities available during publication.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct FactoryConfigurationChoiceEntries {
  /// Selectable immutable references across all non-Build categories.
  pub references: Vec<FactoryReferenceChoice>,
  /// Selectable Project-owned Build Configuration versions.
  pub build_configurations: Vec<(FactoryKey, BuildConfigurationRef)>,
}

/// Validated bounded choice catalogs used to resolve a configuration draft.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FactoryConfigurationChoices {
  build_pipelines: Vec<crate::FactoryBuildPipelineContract>,
  candidate_publications: Vec<FactoryCandidatePublicationChoice>,
  references: BTreeMap<(FactoryChoiceKind, FactoryKey), ImmutableReference>,
  build_configurations: BTreeMap<FactoryKey, BuildConfigurationRef>,
  metadata: BTreeMap<(FactoryChoiceKind, FactoryKey), FactoryChoiceMetadata>,
  role_profiles: BTreeMap<FactoryKey, crate::FactoryRoleProfileCapability>,
  runtime_settings: BTreeMap<FactoryKey, crate::FactoryRuntimeSettingsSupport>,
  authoring_availability: Box<AuthoringAvailability>,
  // Installed history is file-bounded; draft collections have a separate alias bound.
  installation_inventory: bool,
}

/// One owned visibility policy travels with authorized catalog projections.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
struct AuthoringAvailability {
  excluded_roles: std::collections::BTreeSet<crate::FactoryRoleId>,
  retained_executions: Vec<crate::FactoryBuildPipelineSelection>,
}

/// Safe authoring facts from the installed trusted publisher and its Project target.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct FactoryCandidatePublicationChoice {
  /// Installed action plugin. The corresponding Project capability must be visible.
  pub plugin: ImmutableReference,
  /// Immutable delivery target, without its private connector configuration.
  pub target: ImmutableReference,
  /// The Project repository admitted by the installed target policy.
  #[serde(skip)]
  pub repository_id: octacity_server_domain::RepositoryId,
  /// The installed publisher's successful outcome.
  pub outcome: crate::FlowOutcomeDefinition,
  /// Schema definition supplied for new authoring. Older installations retain the exact outcome reference.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub receipt_schema: Option<crate::FlowDataSchema>,
  /// Whether the trusted target can return a verified review URL.
  pub review_url: bool,
  /// The installed adapter can conditionally update the original PR.
  #[serde(skip)]
  pub review_branch_update: bool,
  /// Minimum logical permissions requested by this target. Contains no credential values.
  pub permissions: crate::FactoryPermissionSet,
}

/// Safe deployment-declared capabilities. Absence means no declaration is available;
/// these hints never grant execution authority or replace exact contract validation.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FactoryChoiceMetadata {
  /// Technical node kinds supported by this installed choice.
  pub node_kinds: Vec<crate::FlowNodeKind>,
  /// Supported non-authoritative signal purposes.
  pub signal_purposes: Vec<crate::DecisionSignalPurpose>,
  /// Restrictions this installed capability can enforce.
  pub enforcement: Vec<crate::PermissionCategory>,
  /// Compatible aliases in the same Project catalog, filtered again for the reader.
  pub compatible_choices: Vec<FactoryChoiceCompatibility>,
  /// Editable shape of a declared installed command's exact primary output.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub command_output: Option<crate::FlowDataSchema>,
  /// Bounded deployment-provided declarations for guided permission authoring.
  /// These selectable values are not an execution grant; publication and admission
  /// still validate exact references and intersect authoritative policy.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub permission_declarations: Option<crate::FactoryPermissionSet>,
  /// Read-only facts projected from an installed profile selector, never provider input or credentials.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub profile_selection: Option<FactoryProfileSelectorMetadata>,
  /// Derived installed routing inputs and finite outputs, never a second deployment declaration.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub decision_signal: Option<FactorySignalNodeContract>,
  /// Reviewed Project size-to-label mapping for an installed local Issue writer.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub issue_classification: Option<FactoryIssueClassificationMapping>,
}

/// Public authoring facts for one installed routing action. The private provider plan stays installed.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FactorySignalNodeContract {
  /// Exact installed action, including its policy pin, without credentials.
  pub action: crate::FlowActionBinding,
  /// Existing canonical input contract of the installed evaluation.
  pub input: crate::FlowDataSchema,
  /// Existing finite output contracts; the Flow author chooses their routes.
  pub outcomes: BTreeMap<FactoryKey, crate::FlowDataSchema>,
}

/// A stable policy and exact label identities reused by this Project's Flows.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FactoryIssueClassificationMapping {
  /// Stable ownership key across Flow and mapping versions.
  pub policy: FactoryKey,
  /// Explicit legacy size-to-label mapping; empty for typed Issue fields without label effects.
  pub size_labels: BTreeMap<FactoryKey, FactoryKey>,
}

/// Bounds one reusable mapping and its published action parameters.
pub const MAX_FACTORY_CLASSIFICATION_SIZE_LABELS: usize = 64;

/// Safe installation facts for Console profile-selection authoring.
/// The complete private plan remains in its existing installed owner.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FactoryProfileSelectorMetadata {
  /// Exact installed provider identity.
  pub provider: ImmutableReference,
  /// Exact installed protocol adapter.
  pub adapter: ImmutableReference,
  /// Exact installed model.
  pub model: ImmutableReference,
  /// Semantic criteria version; question text remains private plan content.
  pub question_set: ImmutableReference,
  /// Applicable calibration identity.
  pub calibration: ImmutableReference,
  /// Meaning of provider probabilities.
  pub probability_semantics: ImmutableReference,
  /// Installed rollout authority, independent of Flow authoring.
  pub mode: crate::DecisionSignalMode,
  /// Explicit candidate used by shadow/advisory.
  pub baseline: FactoryKey,
  /// Complete finite answer keys; Flow candidates bind profiles to these exact keys.
  pub candidates: crate::DecisionSignalChoices,
  /// Minimum selected-answer probability in millionths.
  pub minimum_probability: crate::DecisionSignalProbability,
  /// Minimum lead over the next answer in millionths.
  pub minimum_margin: crate::DecisionSignalProbability,
}

/// One typed compatibility relationship within a Project choice catalog.
#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FactoryChoiceCompatibility {
  /// Closed technical category of the compatible choice.
  pub kind: FactoryChoiceKind,
  /// Selectable alias in that category.
  pub alias: FactoryKey,
}

impl FactoryConfigurationChoices {
  /// Adds one deployment-declared reference without rebuilding or losing existing typed metadata.
  pub fn with_reference_choice(mut self, choice: FactoryReferenceChoice) -> Result<Self, FactoryError> {
    let mut entries = self.entries().references;
    entries.push(choice);
    self.references = reference_choice_map(entries, self.installation_inventory)?;
    Ok(self)
  }
  /// Constructs bounded catalogs and rejects duplicate aliases within a category.
  pub fn try_new(entries: FactoryConfigurationChoiceEntries) -> Result<Self, FactoryError> {
    Self::from_entries(entries, false)
  }

  /// Loads a trusted inventory including historical exact bindings, rather than a bounded
  /// authoring document. The installation owner bounds the complete private file in bytes
  /// and each native executor collection separately. `try_new` retains the draft alias bound.
  pub fn try_new_installation(entries: FactoryConfigurationChoiceEntries) -> Result<Self, FactoryError> {
    Self::from_entries(entries, true)
  }

  fn from_entries(
    entries: FactoryConfigurationChoiceEntries,
    installation_inventory: bool,
  ) -> Result<Self, FactoryError> {
    Ok(Self {
      references: reference_choice_map(entries.references, installation_inventory)?,
      build_configurations: choice_map(
        entries.build_configurations,
        FactoryChoiceKind::BuildConfiguration,
        installation_inventory,
      )?,
      metadata: BTreeMap::new(),
      build_pipelines: Vec::new(),
      candidate_publications: Vec::new(),
      role_profiles: BTreeMap::new(),
      runtime_settings: BTreeMap::new(),
      authoring_availability: Box::default(),
      installation_inventory,
    })
  }

  /// Associates an installed target with a selectable plugin; grants no execution rights.
  pub fn with_candidate_publication(mut self, choice: FactoryCandidatePublicationChoice) -> Result<Self, FactoryError> {
    if !self
      .references
      .iter()
      .any(|((kind, _), reference)| *kind == FactoryChoiceKind::NodeCapability && reference == &choice.plugin)
      || choice
        .receipt_schema
        .as_ref()
        .is_some_and(|schema| schema.reference() != choice.outcome.schema())
      || choice.outcome.kind() != crate::FlowOutcomeKind::Success
      || self.candidate_publications.len() >= MAX_CONFIGURATION_CHOICES_PER_KIND
      || self
        .candidate_publications
        .iter()
        .any(|installed| installed.plugin == choice.plugin && installed.target == choice.target)
    {
      return Err(FactoryError::InvalidConfiguration {
        field: "candidate publication choice",
      });
    }
    self.candidate_publications.push(choice);
    Ok(self)
  }

  /// Project targets registered by the installed publication executor.
  pub fn candidate_publications(&self) -> &[FactoryCandidatePublicationChoice] {
    &self.candidate_publications
  }

  /// Adds exact compiler metadata to existing selectable references; no execution authority.
  pub fn with_build_pipeline_contract(
    mut self,
    contract: crate::FactoryBuildPipelineContract,
  ) -> Result<Self, FactoryError> {
    if (contract.execution_contract.is_some() && self.execution_is_retained(&contract))
      || !contract.matches_execution_contract()
      || !self
        .build_configurations
        .values()
        .any(|reference| reference == &contract.build_configuration)
      || [&contract.tool, &contract.plugin, &contract.model_or_tool]
        .iter()
        .any(|reference| !self.references.values().any(|installed| installed == *reference))
    {
      return Err(FactoryError::InvalidConfiguration {
        field: "Build Pipeline contract",
      });
    }
    if !self.build_pipelines.contains(&contract) {
      if self.build_pipelines.len() >= MAX_CONFIGURATION_CHOICES_PER_KIND {
        return Err(FactoryError::InvalidConfiguration {
          field: "Build Pipeline contract count",
        });
      }
      self.build_pipelines.push(contract);
    }
    Ok(self)
  }
  /// Qualifies one exact native implementation as current for a logical contract.
  /// Other installed implementations remain exact choices for retained Run pins.
  pub fn with_current_execution_contract(
    mut self,
    selection: &crate::FactoryBuildPipelineSelection,
    contract: crate::FactoryExecutionContract,
  ) -> Result<Self, FactoryError> {
    let invalid = || FactoryError::InvalidConfiguration {
      field: "installed execution contract",
    };
    if self.build_pipelines.iter().any(|native| {
      native
        .execution_contract
        .as_ref()
        .is_some_and(|current| current.reference() == contract.reference())
    }) || self.authoring_availability.retained_executions.contains(selection)
      || !self
        .unambiguous_build_pipeline_contracts()
        .any(|native| selection.matches(native))
    {
      return Err(invalid());
    }
    let native = self
      .build_pipelines
      .iter_mut()
      .find(|native| selection.matches(native))
      .ok_or_else(invalid)?;
    if native.execution_contract.is_some() {
      return Err(invalid());
    }
    native.execution_contract = Some(contract);
    if !native.matches_execution_contract() {
      return Err(invalid());
    }
    Ok(self)
  }

  /// Keeps an older exact contract resolvable while hiding its native binding from authoring.
  /// Current implementations and newer retained implementations win for an identical digest.
  pub fn with_retained_execution_contract(
    self,
    selection: &crate::FactoryBuildPipelineSelection,
    contract: crate::FactoryExecutionContract,
  ) -> Result<Self, FactoryError> {
    let mut choices = self.with_retained_execution_implementation(selection.clone())?;
    if choices.execution_implementations(contract.reference()).next().is_some() {
      return Ok(choices);
    }
    let invalid = || FactoryError::InvalidConfiguration {
      field: "retained execution contract",
    };
    if !choices
      .unambiguous_build_pipeline_contracts()
      .any(|native| selection.matches(native))
    {
      return Err(invalid());
    }
    let native = choices
      .build_pipelines
      .iter_mut()
      .find(|native| selection.matches(native))
      .ok_or_else(invalid)?;
    native.execution_contract = Some(contract);
    if !native.matches_execution_contract() {
      return Err(invalid());
    }
    Ok(choices)
  }

  /// Trusted installed compiler declarations; they contain no credentials or executable paths.
  pub fn build_pipeline_contracts(&self) -> &[crate::FactoryBuildPipelineContract] {
    &self.build_pipelines
  }
  /// Marks an exact installation-owned selection as history-only for authoring.
  /// Its metadata may be temporarily unqualified or hidden; requalification
  /// cannot restore it as a choice. This grants no execution authority.
  pub fn with_retained_execution_implementation(
    mut self,
    selection: crate::FactoryBuildPipelineSelection,
  ) -> Result<Self, FactoryError> {
    if self
      .build_pipelines
      .iter()
      .any(|native| selection.matches(native) && native.execution_contract.is_some())
    {
      return Err(FactoryError::InvalidConfiguration {
        field: "retained execution implementation",
      });
    }
    if !self.authoring_availability.retained_executions.contains(&selection) {
      self.authoring_availability.retained_executions.push(selection);
    }
    Ok(self)
  }
  /// Installation-owned visibility using the complete exact native selection.
  #[must_use]
  pub fn execution_is_retained(&self, native: &crate::FactoryBuildPipelineContract) -> bool {
    self
      .authoring_availability
      .retained_executions
      .iter()
      .any(|selection| selection.matches(native))
  }

  /// Returns the unique native compiler selected by this installed technical profile.
  pub fn role_profile_implementation(
    &self,
    capability: &crate::FactoryRoleProfileCapability,
  ) -> Option<&crate::FactoryBuildPipelineContract> {
    let selection = capability.execution_selection();
    self
      .unambiguous_build_pipeline_contracts()
      .find(|installed| selection.matches(installed))
  }

  /// Enumerates implementations of one exact logical requirement without choosing a latest Build.
  /// Resolution/fencing belongs to admission; this read grants no execution authority.
  pub fn execution_implementations<'a>(
    &'a self,
    requirement: &'a crate::FactoryExecutionContractRef,
  ) -> impl Iterator<Item = &'a crate::FactoryBuildPipelineContract> {
    self.build_pipelines.iter().filter(move |installed| {
      installed
        .execution_contract
        .as_ref()
        .is_some_and(|contract| contract.reference() == requirement)
    })
  }
  /// Resolves an unambiguous frozen compiler selection, without latest-version substitution.
  /// Conflicting native declarations leave readiness unqualified.
  pub fn build_pipeline_contract(
    &self,
    binding: &crate::FlowBuildBinding,
  ) -> Option<&crate::FactoryBuildPipelineContract> {
    self.unique_build_pipeline_contract(|contract| contract.matches_binding(binding))
  }
  /// Lists only declarations whose exact selection resolves to one installed contract.
  pub fn unambiguous_build_pipeline_contracts(&self) -> impl Iterator<Item = &crate::FactoryBuildPipelineContract> {
    self.build_pipelines.iter().filter(|contract| {
      self
        .unique_build_pipeline_contract(|other| other.shares_selection(contract))
        .is_some()
    })
  }

  /// Whether this toolchain has metadata requiring validation, even for an unknown task digest.
  pub fn has_build_pipeline_contract(&self, binding: &crate::FlowBuildBinding) -> bool {
    self
      .build_pipelines
      .iter()
      .any(|contract| contract.matches_toolchain(binding))
  }

  fn unique_build_pipeline_contract(
    &self,
    matches: impl Fn(&crate::FactoryBuildPipelineContract) -> bool,
  ) -> Option<&crate::FactoryBuildPipelineContract> {
    let mut contracts = self.build_pipelines.iter().filter(|contract| matches(contract));
    let first = contracts.next()?;
    contracts.next().is_none().then_some(first)
  }
  /// Attaches a bounded declaration from the deployment owner to an installed alias.
  /// Unknown aliases and relationships cannot create new selectable choices.
  pub fn with_choice_metadata(
    mut self,
    kind: FactoryChoiceKind,
    alias: FactoryKey,
    mut metadata: FactoryChoiceMetadata,
  ) -> Result<Self, FactoryError> {
    let installed = |kind, alias: &FactoryKey| {
      if kind == FactoryChoiceKind::BuildConfiguration {
        self.build_configurations.contains_key(alias)
      } else {
        self.references.contains_key(&(kind, alias.clone()))
      }
    };
    if !installed(kind, &alias)
      || metadata.decision_signal.as_ref().is_some_and(|contract| {
        kind != FactoryChoiceKind::DecisionSignalPolicy
          || !metadata.node_kinds.contains(&crate::FlowNodeKind::DecisionSignal)
          || !metadata
            .signal_purposes
            .contains(&crate::DecisionSignalPurpose::Routing)
          || contract.outcomes.is_empty()
          || contract.outcomes.len() > crate::MAX_DECISION_SIGNAL_CHOICES + 2
      })
      || metadata
        .compatible_choices
        .iter()
        .any(|choice| !installed(choice.kind, &choice.alias))
      || metadata.issue_classification.as_ref().is_some_and(|mapping| {
        kind != FactoryChoiceKind::NodeCapability
          || mapping.size_labels.len() > MAX_FACTORY_CLASSIFICATION_SIZE_LABELS
          || self
            .metadata
            .iter()
            .any(|(key, value)| key != &(kind, alias.clone()) && value.issue_classification.is_some())
      })
    {
      return Err(FactoryError::InvalidConfiguration {
        field: "choice metadata alias",
      });
    }
    if metadata.node_kinds.len() > crate::FlowNodeKind::VALUES.len()
      || metadata.signal_purposes.len() > crate::DecisionSignalPurpose::VALUES.len()
      || metadata.enforcement.len() > crate::PermissionCategory::ALL.len()
      || metadata.compatible_choices.len() > MAX_CONFIGURATION_CHOICES_PER_KIND
    {
      return Err(FactoryError::CollectionLimitExceeded {
        collection: "choice metadata",
      });
    }
    metadata.node_kinds.sort();
    metadata.node_kinds.dedup();
    metadata.signal_purposes.sort();
    metadata.signal_purposes.dedup();
    metadata.enforcement.sort();
    metadata.enforcement.dedup();
    metadata.compatible_choices.sort();
    metadata.compatible_choices.dedup();
    self.metadata.insert((kind, alias), metadata);
    Ok(self)
  }

  /// Declares private configuration support on an existing installed Runtime alias.
  /// Transport paths stay out of generic choice metadata and discovery responses.
  pub fn with_runtime_settings_support(
    mut self,
    alias: FactoryKey,
    support: crate::FactoryRuntimeSettingsSupport,
  ) -> Result<Self, FactoryError> {
    if !self.role_profiles.contains_key(&alias)
      || support.mcp_executables.len() > crate::MAX_FACTORY_ROLE_PROFILE_ENTRIES
      || support.authenticated_mcp.len() > crate::MAX_FACTORY_ROLE_PROFILE_ENTRIES
      || support.authenticated_mcp.iter().any(|(name, configuration)| {
        crate::validate_factory_mcp_server_name(name.as_str()).is_err()
          || configuration.validate().is_err()
          || configuration.authorization().is_none()
          || !support.mcp_transports.contains(&configuration.server().transport())
      })
      || support.mcp_executables.iter().any(|(path, reference)| {
        crate::FactoryPath::new(path).is_err()
          || !self
            .references
            .iter()
            .any(|((kind, _), value)| *kind == FactoryChoiceKind::NodeCapability && value == reference)
      })
    {
      return Err(FactoryError::InvalidConfiguration {
        field: "Runtime settings support",
      });
    }
    self.runtime_settings.insert(alias, support);
    Ok(self)
  }
  /// Dedicated installed support used by authorized Runtime configuration.
  pub fn runtime_settings_support(&self, alias: &FactoryKey) -> Option<&crate::FactoryRuntimeSettingsSupport> {
    self.runtime_settings.get(alias)
  }

  /// Applies reviewed Project choices without changing independently installed/local authority.
  /// Qualified executable revisions project only existing grants; protocol/model changes require review.
  pub fn with_runtime_settings(mut self, settings: &crate::FactoryRuntimeSettings) -> Result<Self, FactoryError> {
    let Some(mut cap) = self.role_profiles.get(settings.runtime()).cloned() else {
      return Ok(self);
    };
    let original = &settings.definition().toolchain;
    let current = &cap.ceiling.toolchain;
    let qualified = self
      .role_profile_implementation(&cap)
      .is_some_and(|native| native.execution_contract.is_some());
    if current != original
      && !(qualified
        && current.plugin == original.plugin
        && current.model == original.model
        && current.executable.identity() == original.executable.identity())
    {
      self.role_profiles.remove(settings.runtime());
      return Ok(self);
    }
    let permissions = settings
      .definition()
      .permissions
      .for_execution_executable(&original.executable, &current.executable)?;
    let mut execution = settings.execution()?;
    let authority_preserved = crate::resolve_factory_permissions(
      &cap.ceiling.permissions,
      &cap.ceiling.permissions,
      &permissions,
      &cap.local_permissions,
    )
    .is_ok_and(|effective| effective == permissions);
    execution.mcp_servers.retain(|name, _| {
      let server = &settings.definition().mcp_servers[name].server;
      authority_preserved
        && self.runtime_settings.get(settings.runtime()).is_some_and(|support| {
          let entry = &settings.definition().mcp_servers[name];
          let authorization_current = entry.authorization.as_ref().is_none_or(|authorization| {
            support.authenticated_mcp.get(name).is_some_and(|approved| {
              approved.authorization() == Some(authorization)
                && approved.server() == server
                && approved.integration()
                  == entry
                    .integration
                    .as_ref()
                    .and_then(|alias| settings.definition().integrations.get(alias))
            })
          });
          support.mcp_transports.contains(&server.transport())
            && authorization_current
            && match server {
              crate::FactoryMcpServer::Http { .. } => true,
              crate::FactoryMcpServer::Stdio { command, .. } => support
                .mcp_executables
                .get(command)
                .is_some_and(|reference| permissions.executables().any(|allowed| allowed == reference)),
            }
        })
    });
    for (name, binding) in &execution.mcp_servers {
      let required_environment = match &settings.definition().mcp_servers[name].server {
        crate::FactoryMcpServer::Http {
          bearer_token_env_var, ..
        } => bearer_token_env_var.iter().cloned().collect(),
        crate::FactoryMcpServer::Stdio { env_vars, .. } => env_vars.iter().cloned().collect(),
      };
      cap.mcp_required_environment.insert(name.clone(), required_environment);
      // Stable per-Runtime choice identity, bounded even when both authoring names are long.
      let digest = FactoryDigest::sha256(
        "octacity.factory.runtime-mcp-choice.v1",
        &[settings.runtime().as_str().as_bytes(), name.as_str().as_bytes()],
      );
      let alias = FactoryKey::new(format!("runtime-mcp-{digest}"))?;
      self.references.insert(
        (FactoryChoiceKind::NodeCapability, alias),
        binding.configuration.clone(),
      );
    }
    if !self.installation_inventory
      && self
        .references
        .keys()
        .filter(|(kind, _)| *kind == FactoryChoiceKind::NodeCapability)
        .count()
        > MAX_CONFIGURATION_CHOICES_PER_KIND
    {
      return Err(FactoryError::CollectionLimitExceeded {
        collection: "configuration choices",
      });
    }
    // Installed transports retain their exact integration pin when a configured alias changes.
    cap.ceiling.execution.mcp_servers.retain(|_, binding| {
      binding.integration.as_ref().is_none_or(|alias| {
        execution
          .integrations
          .get(alias)
          .is_none_or(|replacement| cap.ceiling.execution.integrations.get(alias) == Some(replacement))
      })
    });
    cap.ceiling.execution.mcp_servers.extend(execution.mcp_servers);
    cap.ceiling.execution.integrations.extend(execution.integrations);
    cap.ceiling.permissions = cap.ceiling.permissions.intersection(&permissions);
    self.role_profiles.insert(settings.runtime().clone(), cap);
    Ok(self)
  }

  /// Attaches a trusted role-profile declaration to an already installed runtime alias.
  /// This extends the same catalog; it cannot install an executable or grant credentials.
  pub fn with_role_profile_capability(
    mut self,
    alias: FactoryKey,
    capability: crate::FactoryRoleProfileCapability,
  ) -> Result<Self, FactoryError> {
    if self.references.get(&(FactoryChoiceKind::NodeCapability, alias.clone()))
      != Some(&capability.ceiling.toolchain.executable)
    {
      return Err(FactoryError::InvalidConfiguration {
        field: "role profile capability alias",
      });
    }
    capability
      .ceiling
      .validate(capability.ceiling.build_configuration.project_id())?;
    if capability.public_environment.len() > crate::MAX_FACTORY_ROLE_PROFILE_ENTRIES {
      return Err(FactoryError::CollectionLimitExceeded {
        collection: "profile environment schema",
      });
    }
    self.role_profiles.insert(alias, capability);
    Ok(self)
  }
  /// Removes a deleted agent from all new candidate qualification, preserving retained content.
  pub fn exclude_role(&mut self, id: crate::FactoryRoleId) {
    self.authoring_availability.excluded_roles.insert(id);
  }
  /// Keeps Role and native execution exclusions when rebuilding an authorized
  /// subset. Projection cannot restore deleted Roles or history-only executors.
  pub fn intersect_authoring_availability(&mut self, source: &Self) {
    self
      .authoring_availability
      .excluded_roles
      .extend(source.authoring_availability.excluded_roles.iter().copied());
    for selection in &source.authoring_availability.retained_executions {
      if !self.authoring_availability.retained_executions.contains(selection) {
        self.authoring_availability.retained_executions.push(selection.clone());
      }
    }
  }
  /// Current eligibility is independent of immutable Role/Profile version reads.
  #[must_use]
  pub fn role_is_available(&self, id: crate::FactoryRoleId) -> bool {
    !self.authoring_availability.excluded_roles.contains(&id)
  }
  /// Borrows exact trusted declarations; authorization filters their dependencies before disclosure.
  #[must_use]
  pub fn role_profile_capabilities(&self) -> &BTreeMap<FactoryKey, crate::FactoryRoleProfileCapability> {
    &self.role_profiles
  }

  /// Restricts an installed declaration to dependencies selectable in this catalog.
  /// Optional unavailable entries are removed from the ceiling, never from a submitted profile.
  /// Callers supply the authorized catalog when filtering operator-visible choices.
  #[must_use]
  pub fn available_role_profile_capability(
    &self,
    alias: &FactoryKey,
    capability: &crate::FactoryRoleProfileCapability,
  ) -> Option<crate::FactoryRoleProfileCapability> {
    if self
      .authoring_availability
      .retained_executions
      .contains(&capability.execution_selection())
    {
      return None;
    }
    let installed = |reference: &ImmutableReference| {
      self
        .references
        .iter()
        .any(|((kind, _), entry)| *kind == FactoryChoiceKind::NodeCapability && entry == reference)
    };
    let definition = &capability.ceiling;
    if !self
      .references
      .contains_key(&(FactoryChoiceKind::NodeCapability, alias.clone()))
      || !self
        .build_configurations
        .values()
        .any(|reference| reference == &definition.build_configuration)
      || ![
        &definition.toolchain.plugin,
        &definition.toolchain.executable,
        &definition.toolchain.model,
      ]
      .into_iter()
      .all(installed)
    {
      return None;
    }
    let named = |kind, name: &FactoryKey| {
      self
        .references
        .iter()
        .any(|((entry_kind, alias), reference)| *entry_kind == kind && (alias == name || reference.identity() == name))
    };
    let permissions = &definition.permissions;
    let mut available = capability.clone();
    available.ceiling.permissions = crate::FactoryPermissionSet::try_new(crate::FactoryPermissionDraft {
      plugins: permissions
        .plugins()
        .filter(|reference| installed(reference))
        .cloned()
        .collect(),
      executables: permissions
        .executables()
        .filter(|reference| installed(reference))
        .cloned()
        .collect(),
      tools: permissions
        .tools()
        .filter(|reference| installed(reference))
        .cloned()
        .collect(),
      commands: permissions
        .commands()
        .filter(|command| installed(command.executable()))
        .cloned()
        .collect(),
      secret_profiles: permissions
        .secret_profiles()
        .filter(|name| named(FactoryChoiceKind::SecretProfile, name))
        .cloned()
        .collect(),
      workload_identity_profiles: permissions
        .workload_identity_profiles()
        .filter(|name| named(FactoryChoiceKind::WorkloadIdentityProfile, name))
        .cloned()
        .collect(),
      max_descendants: permissions.max_descendants(),
      mounts: permissions.mounts().cloned().collect(),
      network_hosts: permissions.network_hosts().cloned().collect(),
      resources: permissions.resources(),
      outputs: permissions.outputs().clone(),
    })
    .ok()?;
    available.ceiling.skills.retain(|_, reference| installed(reference));
    available
      .ceiling
      .execution
      .mcp_servers
      .retain(|_, binding| installed(&binding.configuration));
    Some(available)
  }

  /// Returns a safe declaration for an exact installed category/alias.
  #[must_use]
  pub fn choice_metadata(&self, kind: FactoryChoiceKind, alias: &FactoryKey) -> Option<&FactoryChoiceMetadata> {
    self.metadata.get(&(kind, alias.clone()))
  }
  /// Returns the Project's installed classification mapping with its exact writer.
  pub fn issue_classification(&self) -> Option<(&ImmutableReference, &FactoryIssueClassificationMapping)> {
    self
      .metadata
      .iter()
      .find_map(|(key, metadata)| Some((self.references.get(key)?, metadata.issue_classification.as_ref()?)))
  }

  /// Borrows declared selector facts only for the same exact installed policy.
  pub(crate) fn profile_selector_metadata(
    &self,
    policy: &ImmutableReference,
  ) -> Option<&FactoryProfileSelectorMetadata> {
    self.references.iter().find_map(|((kind, alias), reference)| {
      if *kind == FactoryChoiceKind::DecisionSignalPolicy && reference == policy {
        self.choice_metadata(*kind, alias)?.profile_selection.as_ref()
      } else {
        None
      }
    })
  }

  /// Returns the bounded exact catalog in deterministic category/alias order.
  #[must_use]
  pub fn entries(&self) -> FactoryConfigurationChoiceEntries {
    FactoryConfigurationChoiceEntries {
      references: self
        .references
        .iter()
        .map(|((kind, alias), reference)| FactoryReferenceChoice {
          kind: *kind,
          alias: alias.clone(),
          reference: reference.clone(),
        })
        .collect(),
      build_configurations: self
        .build_configurations
        .iter()
        .map(|(alias, reference)| (alias.clone(), reference.clone()))
        .collect(),
    }
  }

  /// Checks every exact runtime, verifier, model and Build reference without consulting worker capacity.
  /// Role/profile settings and effective enforcement remain the profile capability validator's responsibility.
  #[must_use]
  pub fn supports_build_binding(&self, build: &crate::FlowBuildBinding) -> bool {
    let selectable = |kind, reference: &ImmutableReference| {
      self
        .references
        .iter()
        .any(|((entry_kind, _), entry)| *entry_kind == kind && entry == reference)
    };
    [&build.tool, build.result_tool(), &build.plugin]
      .into_iter()
      .all(|reference| selectable(FactoryChoiceKind::NodeCapability, reference))
      && (selectable(FactoryChoiceKind::NodeCapability, &build.model_or_tool)
        || selectable(FactoryChoiceKind::DecisionSignalModel, &build.model_or_tool))
      && self
        .build_configurations
        .values()
        .any(|reference| reference == &build.build_configuration)
      && build.evidence.iter().all(|evidence| {
        selectable(FactoryChoiceKind::NodeCapability, evidence.tool())
          && selectable(FactoryChoiceKind::NodeCapability, evidence.plugin())
      })
  }

  /// Resolves one explicitly selected immutable Build configuration alias.
  pub fn resolve_build_configuration(&self, alias: &FactoryKey) -> Result<BuildConfigurationRef, FactoryError> {
    resolve_choice(&self.build_configurations, alias, FactoryChoiceKind::BuildConfiguration)
  }

  fn resolve_reference(&self, kind: FactoryChoiceKind, alias: &FactoryKey) -> Result<ImmutableReference, FactoryError> {
    if kind == FactoryChoiceKind::BuildConfiguration {
      return Err(FactoryError::InvalidConfiguration {
        field: "choice category",
      });
    }
    self
      .references
      .get(&(kind, alias.clone()))
      .cloned()
      .ok_or(FactoryError::UnknownChoiceAlias { kind })
  }
}

/// Per-configuration work-in-progress ceilings.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(try_from = "FactoryWipLimitsWire")]
pub struct FactoryWipLimits {
  max_active_runs: u32,
  max_active_nodes: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FactoryWipLimitsWire {
  max_active_runs: u32,
  max_active_nodes: u32,
}

impl TryFrom<FactoryWipLimitsWire> for FactoryWipLimits {
  type Error = FactoryError;

  fn try_from(wire: FactoryWipLimitsWire) -> Result<Self, Self::Error> {
    Self::new(wire.max_active_runs, wire.max_active_nodes)
  }
}

impl FactoryWipLimits {
  /// Constructs positive WIP limits within product safety ceilings.
  pub const fn new(max_active_runs: u32, max_active_nodes: u32) -> Result<Self, FactoryError> {
    if max_active_runs == 0 || max_active_runs > MAX_FACTORY_ACTIVE_RUNS {
      return Err(FactoryError::InvalidConfiguration {
        field: "max_active_runs",
      });
    }
    if max_active_nodes == 0 || max_active_nodes > MAX_FACTORY_ACTIVE_NODES {
      return Err(FactoryError::InvalidConfiguration {
        field: "max_active_nodes",
      });
    }
    Ok(Self {
      max_active_runs,
      max_active_nodes,
    })
  }

  /// Returns the maximum concurrently admitted runs.
  #[must_use]
  pub const fn max_active_runs(self) -> u32 {
    self.max_active_runs
  }

  /// Returns the maximum concurrently active node attempts.
  #[must_use]
  pub const fn max_active_nodes(self) -> u32 {
    self.max_active_nodes
  }
}

/// Immutable purpose-specific Decision Signal selection.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DecisionSignalProfile {
  purpose: DecisionSignalPurpose,
  provider: ImmutableReference,
  adapter: ImmutableReference,
  model: ImmutableReference,
  question_set: ImmutableReference,
  policy: ImmutableReference,
  mode: DecisionSignalMode,
  fallback: DecisionSignalFallback,
  budget: BudgetLimit,
  routes: Option<DecisionSignalRouteSet>,
}

/// Named exact inputs for one resolved Decision Signal profile.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DecisionSignalProfileDefinition {
  /// Purpose governed by this profile.
  pub purpose: DecisionSignalPurpose,
  /// Exact decision-service identity.
  pub provider: ImmutableReference,
  /// Exact protocol-adapter identity.
  pub adapter: ImmutableReference,
  /// Exact model identity.
  pub model: ImmutableReference,
  /// Exact versioned question-set identity.
  pub question_set: ImmutableReference,
  /// Exact deterministic consumption-policy identity.
  pub policy: ImmutableReference,
  /// Configured rollout authority.
  pub mode: DecisionSignalMode,
  /// Fail-closed fallback for an unavailable or unusable signal.
  pub fallback: DecisionSignalFallback,
  /// Hard budget for one signal request.
  pub budget: BudgetLimit,
  /// Finite outgoing routes for a routing profile.
  pub routes: Option<DecisionSignalRouteSet>,
}

impl DecisionSignalProfile {
  /// Constructs one exact resolved profile with purpose-compatible routing data.
  pub fn new(definition: DecisionSignalProfileDefinition) -> Result<Self, FactoryError> {
    if matches!(definition.purpose, DecisionSignalPurpose::Routing) != definition.routes.is_some() {
      return Err(FactoryError::InvalidConfiguration {
        field: "decision_signal_routes",
      });
    }
    Ok(Self::from_resolved(definition))
  }

  pub(crate) fn from_resolved(definition: DecisionSignalProfileDefinition) -> Self {
    Self {
      purpose: definition.purpose,
      provider: definition.provider,
      adapter: definition.adapter,
      model: definition.model,
      question_set: definition.question_set,
      policy: definition.policy,
      mode: definition.mode,
      fallback: definition.fallback,
      budget: definition.budget,
      routes: definition.routes,
    }
  }

  /// Returns the profile purpose.
  #[must_use]
  pub const fn purpose(&self) -> DecisionSignalPurpose {
    self.purpose
  }

  /// Returns the exact decision service identity.
  #[must_use]
  pub const fn provider(&self) -> &ImmutableReference {
    &self.provider
  }

  /// Returns the exact provider adapter identity.
  #[must_use]
  pub const fn adapter(&self) -> &ImmutableReference {
    &self.adapter
  }

  /// Returns the exact model identity.
  #[must_use]
  pub const fn model(&self) -> &ImmutableReference {
    &self.model
  }

  /// Returns the exact versioned question set.
  #[must_use]
  pub const fn question_set(&self) -> &ImmutableReference {
    &self.question_set
  }

  /// Returns the exact deterministic consumption policy.
  #[must_use]
  pub const fn policy(&self) -> &ImmutableReference {
    &self.policy
  }

  /// Returns the rollout authority.
  #[must_use]
  pub const fn mode(&self) -> DecisionSignalMode {
    self.mode
  }

  /// Returns the fail-closed fallback.
  #[must_use]
  pub const fn fallback(&self) -> DecisionSignalFallback {
    self.fallback
  }

  /// Returns the hard budget for one provider request.
  #[must_use]
  pub const fn budget(&self) -> BudgetLimit {
    self.budget
  }

  /// Returns the immutable outgoing route domain for a routing profile.
  #[must_use]
  pub const fn routes(&self) -> Option<&DecisionSignalRouteSet> {
    self.routes.as_ref()
  }
}

/// Exact immutable evaluation selection for one configuration version.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct EvaluationPolicy {
  criterion_packs: Vec<ImmutableReference>,
  evaluators: Vec<ImmutableReference>,
  required_quorum: u16,
  budget: BudgetLimit,
}

impl EvaluationPolicy {
  /// Constructs a canonical immutable evaluation selection.
  pub fn try_new(
    mut criterion_packs: Vec<ImmutableReference>,
    mut evaluators: Vec<ImmutableReference>,
    required_quorum: u16,
    budget: BudgetLimit,
  ) -> Result<Self, FactoryError> {
    validate_unique_references(&criterion_packs, MAX_CRITERION_PACKS, "criterion packs")?;
    validate_unique_references(&evaluators, MAX_EVALUATORS, "evaluators")?;
    validate_unique_reference_identities(&criterion_packs, "criterion pack identities")?;
    validate_unique_reference_identities(&evaluators, "evaluator identities")?;
    if required_quorum == 0 || usize::from(required_quorum) > evaluators.len() {
      return Err(FactoryError::InvalidConfiguration {
        field: "evaluator quorum",
      });
    }
    criterion_packs.sort();
    evaluators.sort();
    Ok(Self {
      criterion_packs,
      evaluators,
      required_quorum,
      budget,
    })
  }

  /// Returns the exact selected criterion packs.
  #[must_use]
  pub fn criterion_packs(&self) -> &[ImmutableReference] {
    &self.criterion_packs
  }

  /// Returns the exact selected evaluator capabilities.
  #[must_use]
  pub fn evaluators(&self) -> &[ImmutableReference] {
    &self.evaluators
  }

  /// Returns the deterministic evaluator quorum.
  #[must_use]
  pub const fn required_quorum(&self) -> u16 {
    self.required_quorum
  }

  /// Returns the evaluation hard budget.
  #[must_use]
  pub const fn budget(&self) -> BudgetLimit {
    self.budget
  }
}

/// Complete unresolved definition submitted for immutable publication.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FactoryConfigurationDraft {
  /// Alias of the immutable admission policy governing later Work selection.
  pub admission_policy: crate::FactoryPolicySelection<crate::FactoryLaunchPolicyRef>,
  /// Explicit pinned Flow journey; publication rejects an absent definition.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub flow: Option<crate::FactoryFlowConfiguration>,
  /// Per-configuration work-in-progress limits.
  pub wip_limits: FactoryWipLimits,
  /// Hard budget enclosing every configured node and nested Flow execution.
  pub hard_budget: BudgetLimit,
  /// Alias of the deny-by-default permission ceiling selected for later intersection.
  pub permission_ceiling: crate::FactoryPolicySelection<crate::FactoryAccessProfileRef>,
  /// Whether later Work admission may select this version.
  pub enabled: bool,
}

/// Exact selected policy bindings, before resolving their Project-owned contents.
pub struct FactoryConfigurationPolicyBindings {
  /// Immutable launch binding.
  pub admission_policy: crate::FactoryPolicyBinding<crate::FactoryLaunchPolicyRef>,
  /// Immutable access binding.
  pub permission_ceiling: crate::FactoryPolicyBinding<crate::FactoryAccessProfileRef>,
}

impl FactoryConfigurationDraft {
  /// Resolves installed aliases and validates the ownership and representation of both selections.
  pub fn resolve_policy_bindings(
    &self,
    project_id: ProjectId,
    choices: &FactoryConfigurationChoices,
  ) -> Result<FactoryConfigurationPolicyBindings, FactoryError> {
    use crate::{FactoryPolicyBinding as Binding, FactoryPolicySelection as Selection};
    if self.admission_policy.project_policy().is_some() != self.permission_ceiling.project_policy().is_some()
      || self
        .admission_policy
        .project_policy()
        .is_some_and(|r| r.project_id != project_id)
      || self
        .permission_ceiling
        .project_policy()
        .is_some_and(|r| r.project_id != project_id)
    {
      return Err(FactoryError::InvalidConfiguration {
        field: "Project policy bindings",
      });
    }
    let admission_policy = match &self.admission_policy {
      Selection::Legacy(alias) => {
        Binding::Legacy(choices.resolve_reference(FactoryChoiceKind::AdmissionPolicy, alias)?)
      }
      Selection::Project { project_policy } => Binding::Project {
        project_policy: project_policy.clone(),
      },
    };
    let permission_ceiling = match &self.permission_ceiling {
      Selection::Legacy(alias) => {
        Binding::Legacy(choices.resolve_reference(FactoryChoiceKind::PermissionCeiling, alias)?)
      }
      Selection::Project { project_policy } => Binding::Project {
        project_policy: project_policy.clone(),
      },
    };

    Ok(FactoryConfigurationPolicyBindings {
      admission_policy,
      permission_ceiling,
    })
  }
}

/// One validated immutable Factory Configuration version.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FactoryConfiguration {
  reference: FactoryConfigurationRef,
  admission_policy: crate::FactoryPolicyBinding<crate::FactoryLaunchPolicyRef>,
  flow: crate::FactoryFlowConfiguration,
  wip_limits: FactoryWipLimits,
  hard_budget: BudgetLimit,
  permission_ceiling: crate::FactoryPolicyBinding<crate::FactoryAccessProfileRef>,
  enabled: bool,
}

impl FactoryConfiguration {
  /// Resolves aliases and publishes one validated immutable configuration version.
  pub fn publish(
    id: FactoryConfigurationId,
    version: FactoryConfigurationVersion,
    project_id: ProjectId,
    definition_digest: FactoryDigest,
    draft: FactoryConfigurationDraft,
    choices: &FactoryConfigurationChoices,
  ) -> Result<Self, FactoryError> {
    let FactoryConfigurationPolicyBindings {
      admission_policy,
      permission_ceiling,
    } = draft.resolve_policy_bindings(project_id, choices)?;

    let flow = draft
      .flow
      .ok_or(FactoryError::InvalidConfiguration { field: "required Flow" })?;
    flow.validate(
      &FactoryConfigurationRef::new(id, version, project_id, definition_digest),
      draft.hard_budget,
      draft.wip_limits,
    )?;
    for definition in flow.closure.definitions() {
      for node in definition.nodes() {
        if let Some(selection) = node.profile_selection() {
          selection.validate_capabilities(choices)?;
        }
      }
    }
    let configuration = Self {
      reference: FactoryConfigurationRef::new(id, version, project_id, definition_digest),
      admission_policy,
      flow,
      wip_limits: draft.wip_limits,
      hard_budget: draft.hard_budget,
      permission_ceiling,
      enabled: draft.enabled,
    };
    configuration.validate_document_size()?;
    Ok(configuration)
  }

  /// Checks the complete resolved document, including all of its retained Flow schemas.
  pub fn validate_document_size(&self) -> Result<(), FactoryError> {
    let actual = crate::value::compact_json_size(self).map_err(|_| FactoryError::InvalidConfiguration {
      field: "Factory Configuration document",
    })?;
    if actual > MAX_FACTORY_CONFIGURATION_DOCUMENT_BYTES {
      return Err(FactoryError::ConfigurationDocumentTooLarge {
        actual,
        maximum: MAX_FACTORY_CONFIGURATION_DOCUMENT_BYTES,
      });
    }
    Ok(())
  }

  /// Publishes the immediately following immutable version without mutating this version.
  pub fn replace(
    &self,
    version: FactoryConfigurationVersion,
    definition_digest: FactoryDigest,
    draft: FactoryConfigurationDraft,
    choices: &FactoryConfigurationChoices,
  ) -> Result<Self, FactoryError> {
    if self.reference.version().get().checked_add(1) != Some(version.get()) {
      return Err(FactoryError::InvalidConfiguration {
        field: "replacement version",
      });
    }
    Self::publish(
      self.reference.id(),
      version,
      self.reference.project_id(),
      definition_digest,
      draft,
      choices,
    )
  }

  /// Returns the exact version reference used when admitting Work.
  #[must_use]
  pub const fn reference(&self) -> &FactoryConfigurationRef {
    &self.reference
  }

  /// Returns the exact immutable admission policy.
  #[must_use]
  pub const fn admission_policy(&self) -> &crate::FactoryPolicyBinding<crate::FactoryLaunchPolicyRef> {
    &self.admission_policy
  }

  /// Returns the required exact immutable Flow journey.
  #[must_use]
  pub const fn flow(&self) -> &crate::FactoryFlowConfiguration {
    &self.flow
  }

  /// Returns the work-in-progress limits.
  #[must_use]
  pub const fn wip_limits(&self) -> FactoryWipLimits {
    self.wip_limits
  }

  /// Returns the configuration-wide hard budget.
  #[must_use]
  pub const fn hard_budget(&self) -> BudgetLimit {
    self.hard_budget
  }

  /// Returns the exact permission ceiling selected for later pure intersection.
  #[must_use]
  pub const fn permission_ceiling(&self) -> &crate::FactoryPolicyBinding<crate::FactoryAccessProfileRef> {
    &self.permission_ceiling
  }

  /// Reports whether later Work admission may select this configuration version.
  #[must_use]
  pub const fn is_enabled(&self) -> bool {
    self.enabled
  }
}

fn choice_map<T>(
  entries: Vec<(FactoryKey, T)>,
  kind: FactoryChoiceKind,
  installation_inventory: bool,
) -> Result<BTreeMap<FactoryKey, T>, FactoryError> {
  if !installation_inventory && entries.len() > MAX_CONFIGURATION_CHOICES_PER_KIND {
    return Err(FactoryError::CollectionLimitExceeded {
      collection: "configuration choices",
    });
  }
  let mut choices = BTreeMap::new();
  for (alias, value) in entries {
    if choices.insert(alias, value).is_some() {
      return Err(FactoryError::DuplicateChoiceAlias { kind });
    }
  }
  Ok(choices)
}

fn reference_choice_map(
  entries: Vec<FactoryReferenceChoice>,
  installation_inventory: bool,
) -> Result<BTreeMap<(FactoryChoiceKind, FactoryKey), ImmutableReference>, FactoryError> {
  let mut counts = BTreeMap::<FactoryChoiceKind, usize>::new();
  let mut choices = BTreeMap::new();
  for entry in entries {
    if entry.kind == FactoryChoiceKind::BuildConfiguration {
      return Err(FactoryError::InvalidConfiguration {
        field: "choice category",
      });
    }
    let count = counts.entry(entry.kind).or_default();
    *count += 1;
    if !installation_inventory && *count > MAX_CONFIGURATION_CHOICES_PER_KIND {
      return Err(FactoryError::CollectionLimitExceeded {
        collection: "configuration choices",
      });
    }
    if choices.insert((entry.kind, entry.alias), entry.reference).is_some() {
      return Err(FactoryError::DuplicateChoiceAlias { kind: entry.kind });
    }
  }
  Ok(choices)
}

fn resolve_choice<T: Clone>(
  choices: &BTreeMap<FactoryKey, T>,
  alias: &FactoryKey,
  kind: FactoryChoiceKind,
) -> Result<T, FactoryError> {
  choices
    .get(alias)
    .cloned()
    .ok_or(FactoryError::UnknownChoiceAlias { kind })
}

fn validate_unique_references(
  references: &[ImmutableReference],
  maximum: usize,
  collection: &'static str,
) -> Result<(), FactoryError> {
  validate_count(references, 1, maximum, collection)?;
  if references.iter().collect::<HashSet<_>>().len() != references.len() {
    return Err(FactoryError::InvalidConfiguration { field: collection });
  }
  Ok(())
}

fn validate_unique_reference_identities(
  references: &[ImmutableReference],
  collection: &'static str,
) -> Result<(), FactoryError> {
  if references
    .iter()
    .map(ImmutableReference::identity)
    .collect::<HashSet<_>>()
    .len()
    != references.len()
  {
    return Err(FactoryError::InvalidConfiguration { field: collection });
  }
  Ok(())
}

fn validate_count<T>(
  values: &[T],
  minimum: usize,
  maximum: usize,
  collection: &'static str,
) -> Result<(), FactoryError> {
  if values.len() < minimum || values.len() > maximum {
    return Err(FactoryError::CollectionLimitExceeded { collection });
  }
  Ok(())
}
