//! Code availability is an authorized projection of existing Repository definitions.
use crate::{
  ApplicationError, FactoryAdmissionDeadline, FactoryValidationDiagnostics, ManagementAuthorizationPolicy,
  ManagementRequestContext,
};
use octacity_server_domain::{ImmutableRevision, ProjectId, RepositorySourceSelection};
use octacity_server_factory::{
  FactoryDigest, FactoryFlowConfiguration, FactoryKey, FactoryRepositoryRef, FlowCodeBinding, FlowCodeRevision,
  FlowCodeScope, FlowDefinition, FlowInputBinding, FlowNodeKind, FlowValueMapping, ImmutableReference, MountMode,
};
use octacity_server_store::{ConfigurationStore, PrReworkIntent, PublishedRepository};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Shared exact reference over the Repository owner's immutable definition.
pub fn repository_reference(repository: &PublishedRepository) -> Result<FactoryRepositoryRef, ApplicationError> {
  Ok(FactoryRepositoryRef {
    project_id: repository.project_id,
    id: repository.id,
    version: repository.version,
    definition_digest: FactoryDigest::content_sha256(
      &serde_json::to_vec(&repository.definition).map_err(|_| ApplicationError::invalid())?,
    ),
  })
}

/// Compare GitHub repository identities, accepting the provider's HTTPS clone form.
pub(crate) fn same_check_repository(locator: &str, required: &str) -> bool {
  fn github_path(locator: &str) -> Option<(&str, &str)> {
    let (scheme, address) = locator.split_once("://")?;
    let (authority, path) = address.split_once('/')?;
    if !scheme.eq_ignore_ascii_case("https") || !authority.eq_ignore_ascii_case("github.com") {
      return None;
    }
    let mut parts = path.split('/').filter(|part| !part.is_empty());
    let owner = parts.next()?;
    let repository = parts.next()?;
    let repository = repository.strip_suffix(".git").unwrap_or(repository);
    let valid = |part: &str| {
      !matches!(part, "" | "." | "..")
        && part
          .bytes()
          .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
    };
    (parts.next().is_none() && valid(owner) && valid(repository)).then_some((owner, repository))
  }
  locator == required
    || github_path(locator).zip(github_path(required)).is_some_and(
      |((owner, repo), (expected_owner, expected_repo))| {
        owner.eq_ignore_ascii_case(expected_owner) && repo.eq_ignore_ascii_case(expected_repo)
      },
    )
}

/// Only this versioned input contract reserves the public check plan fields.
pub(crate) fn uses_repository_check_plan(schema: &ImmutableReference) -> bool {
  schema.identity().as_str() == "factory.base.protected_validation_input"
    && matches!(schema.version().as_str(), "v2" | "v3")
}

pub(crate) fn requires_repository_targets(schema: &ImmutableReference) -> bool {
  uses_repository_check_plan(schema) && schema.version().as_str() == "v3"
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RepositoryCheck {
  pub(crate) class: FactoryKey,
  pub(crate) argv: Vec<String>,
}

fn unittest_target(target: &str) -> bool {
  target.split('.').all(|part| {
    let mut bytes = part.bytes();
    bytes
      .next()
      .is_some_and(|byte| byte.is_ascii_alphabetic() || byte == b'_')
      && bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
  })
}

/// Use the same plan decoder during authoring and when materializing the frozen input.
pub(crate) fn parse_repository_checks(
  value: &serde_json::Value,
  require_targets: bool,
) -> Option<Vec<RepositoryCheck>> {
  let checks = Vec::<RepositoryCheck>::deserialize(value).ok()?;
  if checks.is_empty() || checks.len() > 8 {
    return None;
  }
  let mut classes = BTreeSet::new();
  for check in &checks {
    if check.argv.is_empty()
      || check.argv.len() > 32
      || check
        .argv
        .iter()
        .any(|arg| arg.is_empty() || arg.len() > 512 || arg.contains('\0'))
    {
      return None;
    }
    if require_targets {
      let [program, flag, module, targets @ ..] = check.argv.as_slice() else {
        return None;
      };
      if program != "python3"
        || flag != "-m"
        || module != "unittest"
        || targets.is_empty()
        || !targets.iter().all(|target| unittest_target(target))
        || !classes.insert(&check.class)
      {
        return None;
      }
    }
  }
  Some(checks)
}

/// Reads the literal repository requirement of a configured verification step.
pub fn required_check_source<'a>(
  binding: Option<&'a FlowInputBinding>,
  schema: Option<&ImmutableReference>,
) -> Result<Option<&'a str>, ApplicationError> {
  let Some(schema) = schema.filter(|schema| uses_repository_check_plan(schema)) else {
    return Ok(None);
  };
  let constant = |name| match binding.map(|binding| binding.mapping().value()) {
    Some(FlowValueMapping::Object { fields }) => fields.iter().find_map(|(key, mapping)| match mapping {
      FlowValueMapping::Constant { value } if key.as_str() == name => Some(value),
      _ => None,
    }),
    _ => None,
  };
  if requires_repository_targets(schema)
    && constant("repository_checks")
      .and_then(|value| parse_repository_checks(value, true))
      .is_none()
  {
    return Err(FactoryValidationDiagnostics::invalid("/inputs/repository_checks"));
  }
  constant("repository_check_source")
    .and_then(serde_json::Value::as_str)
    .map(Some)
    .ok_or_else(ApplicationError::invalid)
}

/// Metadata validation performs no VCS resolution, credential read or permission mutation.
pub(crate) async fn validate_sources(
  closure: &octacity_server_factory::PinnedFlowDefinitionClosure,
  project: ProjectId,
  repositories: Option<&dyn ConfigurationStore>,
  policy: &dyn ManagementAuthorizationPolicy,
  context: &ManagementRequestContext,
  deadline: FactoryAdmissionDeadline<'_>,
) -> Result<(), ApplicationError> {
  let source_root = octacity_server_factory::FactoryPath::new(octacity_protocol::FACTORY_SOURCE_ROOT)
    .map_err(|_| ApplicationError::invalid())?;
  for definition in closure.definitions() {
    for node in definition.nodes() {
      if node.kind() == FlowNodeKind::BuildCommand
        && required_check_source(node.input_binding(), node.input_schema())?.is_some()
      {
        match node.code() {
          Some(FlowCodeBinding::Source {
            revision: FlowCodeRevision::AcceptedCandidate { .. },
            scope,
            access,
            ..
          }) => {
            if *scope != FlowCodeScope::Repository || *access != MountMode::ReadOnly {
              return Err(invalid_binding(node.key(), "/code/scope"));
            }
          }
          _ => return Err(invalid_binding(node.key(), "/code/revision")),
        }
      }
      for mount in node
        .permissions()
        .mounts()
        .filter(|mount| source_root.contains(mount.root()) || mount.root().contains(&source_root))
      {
        match node.code() {
          Some(octacity_server_factory::FlowCodeBinding::None) => {
            return Err(invalid_binding(node.key(), "/code/access"));
          }
          Some(octacity_server_factory::FlowCodeBinding::Source {
            access: octacity_server_factory::MountMode::ReadOnly,
            ..
          }) if mount.mode() == octacity_server_factory::MountMode::ReadWrite => {
            return Err(invalid_binding(node.key(), "/code/access"));
          }
          _ => (),
        }
      }
    }
    for (alias, source) in definition.code_sources().into_iter().flatten() {
      let field = format!("/code_sources/{alias}/repository");
      let reference = &source.repository;
      if reference.project_id != project {
        return Err(FactoryValidationDiagnostics::invalid(&field));
      }
      let repositories = repositories.ok_or_else(|| FactoryValidationDiagnostics::unavailable(&field))?;
      deadline
        .run(
          crate::factory::authoring::factory_configuration_choices::require_visible_reference(
            policy,
            context,
            crate::ManagementResourceKind::Repository,
            reference.id,
          ),
        )
        .await
        .map_err(|_| FactoryValidationDiagnostics::unavailable(&field))?;
      let repository = deadline
        .run(repositories.repository_version(reference.id, reference.version))
        .await
        .map_err(|_| FactoryValidationDiagnostics::unavailable(&field))?;
      if repository_reference(&repository)? != *reference {
        return Err(FactoryValidationDiagnostics::invalid(&field));
      }
      crate::triggers::manual_trigger::select_source(&source.selection, &repository)
        .map_err(|_| FactoryValidationDiagnostics::invalid(format!("/code_sources/{alias}/selection")))?;
      for node in definition.nodes() {
        if let Some(FlowCodeBinding::Source { source: selected, .. }) = node.code()
          && selected == alias
          && node.kind() == FlowNodeKind::BuildCommand
          && let Some(required) = required_check_source(node.input_binding(), node.input_schema())?
          && !same_check_repository(repository.definition.repository_locator.as_str(), required)
        {
          return Err(invalid_binding(node.key(), &field));
        }
        if let Some(octacity_server_factory::FlowCodeBinding::Source {
          source: selected,
          revision: octacity_server_factory::FlowCodeRevision::ExactRevision { revision },
          ..
        }) = node.code()
          && selected == alias
        {
          crate::triggers::manual_trigger::select_source(
            &octacity_server_domain::RepositorySourceSelection::ExactRevision(revision.clone()),
            &repository,
          )
          .map_err(|_| invalid_binding(node.key(), "/code/revision"))?;
        }
      }
    }
  }
  Ok(())
}

/// Maps domain locations to the ordinary validation report without deriving authority in the UI.
pub(crate) fn validation_error(error: &octacity_server_factory::FactoryError) -> Option<ApplicationError> {
  let octacity_server_factory::FactoryError::InvalidCodeBinding { context } = error else {
    return None;
  };
  Some(invalid_binding(&context.node, context.field))
}
fn invalid_binding(node: &octacity_server_factory::FactoryKey, field: &str) -> ApplicationError {
  let ApplicationError::FactoryValidation(mut report) = FactoryValidationDiagnostics::invalid(field) else {
    unreachable!();
  };
  report.errors[0].node = Some(node.clone());
  ApplicationError::FactoryValidation(report)
}

/// Resolves only used declarations after the entire catalogue passed authorization.
/// All pins exist before admission publication or any protected execution I/O.
pub(crate) async fn resolve_used_sources(
  flow: &FactoryFlowConfiguration,
  repositories: Option<&dyn ConfigurationStore>,
  revisions: &dyn crate::RevisionResolver,
  rework_code_base: Option<(&PublishedRepository, &ImmutableRevision)>,
  deadline: FactoryAdmissionDeadline<'_>,
) -> Result<Vec<octacity_server_factory::FlowCodePin>, ApplicationError> {
  use octacity_server_factory::{ExactSubject, FlowCodePin};
  let rework_pin = if let Some((repository, head)) = rework_code_base {
    rework_checkout_source(flow, &repository_reference(repository)?, head)?.map(|source| (source, head))
  } else {
    None
  };
  let mut pins = vec![];
  for definition in flow.closure.definitions() {
    for alias in admitted_base_sources(definition) {
      let source = definition
        .code_sources()
        .and_then(|sources| sources.get(alias))
        .ok_or_else(ApplicationError::invalid)?;
      // Rework has already verified the PR's exact revision under this immutable Repository version.
      let revision = if let Some((pinned_source, head)) = rework_pin
        && definition.reference() == flow.closure.root()
        && pinned_source == alias
      {
        head.clone()
      } else {
        let repositories = repositories.ok_or_else(ApplicationError::invalid)?;
        let repository = deadline
          .run(repositories.repository_version(source.repository.id, source.repository.version))
          .await?;
        let selection = crate::triggers::manual_trigger::select_source(&source.selection, &repository)
          .map_err(|_| ApplicationError::invalid())?;
        revisions
          .resolve(crate::RevisionResolutionRequest { repository, selection })
          .await
          .map_err(crate::factory::admission::factory_admission::map_revision_error)?
      };
      pins.push(FlowCodePin {
        definition: definition.reference(),
        source: alias.clone(),
        subject: ExactSubject::new(source.repository.project_id, source.repository.id, revision),
      });
    }
  }
  Ok(pins)
}

fn rework_checkout_source<'a>(
  flow: &'a FactoryFlowConfiguration,
  repository: &FactoryRepositoryRef,
  head: &ImmutableRevision,
) -> Result<Option<&'a FactoryKey>, ApplicationError> {
  // The legacy handoff terminates at the entry gate and has no Coder to pin.
  if PrReworkIntent::input_contract(&flow.closure, &flow.data_schemas)
    .is_none_or(|schema| schema.reference().version().as_str() != octacity_server_store::PR_REWORK_EXECUTION_VERSION)
  {
    return Ok(None);
  }
  let definition = flow
    .closure
    .definition(flow.closure.root())
    .ok_or_else(ApplicationError::invalid)?;
  let mismatch = |node: &FactoryKey, field| {
    let mut diagnostics = FactoryValidationDiagnostics::single_issue(field, "pr_rework_checkout_mismatch", None);
    diagnostics.errors[0].node = Some(node.clone());
    ApplicationError::FactoryValidation(Box::new(diagnostics))
  };
  let mut coders = definition
    .nodes()
    .iter()
    .filter(|node| PrReworkIntent::is_execution_coder(node, &flow.data_schemas));
  let coder = coders.next().ok_or_else(|| mismatch(definition.entry(), "/nodes"))?;
  if coders.next().is_some() {
    return Err(mismatch(definition.entry(), "/nodes"));
  }
  // An implicit checkout already uses the exact Work subject.
  let Some(code) = coder.code() else { return Ok(None) };
  let mismatch = || mismatch(coder.key(), "/code/revision");
  let FlowCodeBinding::Source { source, revision, .. } = code else {
    return Err(mismatch());
  };
  let declared = definition
    .code_sources()
    .and_then(|sources| sources.get(source))
    .ok_or_else(mismatch)?;
  if &declared.repository != repository {
    return Err(mismatch());
  }
  match revision {
    FlowCodeRevision::AdmittedBase if !matches!(&declared.selection, RepositorySourceSelection::ExactRevision(pinned) if pinned != head) => {
      Ok(Some(source))
    }
    FlowCodeRevision::ExactRevision { revision } if revision == head => Ok(None),
    _ => Err(mismatch()),
  }
}

fn admitted_base_sources(definition: &FlowDefinition) -> BTreeSet<&FactoryKey> {
  definition
    .nodes()
    .iter()
    .filter_map(|node| match node.code() {
      Some(FlowCodeBinding::Source {
        source,
        revision: FlowCodeRevision::AdmittedBase,
        ..
      }) => Some(source),
      _ => None,
    })
    .collect()
}
