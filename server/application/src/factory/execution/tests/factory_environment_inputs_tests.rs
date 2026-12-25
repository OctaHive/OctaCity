use std::{collections::BTreeMap, sync::Mutex};

use crate::{CandidateFileSource, RevisionResolutionError, RevisionResolutionRequest, RevisionResolver};
use octacity_server_domain::ImmutableRevision;
use octacity_server_factory::FactoryRepositoryPath;
use octacity_server_store::PublishedRepository;

use super::super::factory_environment_inputs::read_environment_files;

#[derive(Default)]
struct Revisions(Mutex<Vec<ImmutableRevision>>);

#[async_trait::async_trait]
impl RevisionResolver for Revisions {
  async fn resolve(&self, _: RevisionResolutionRequest) -> Result<ImmutableRevision, RevisionResolutionError> {
    panic!("a branch must never be resolved during preparation")
  }

  async fn read_files(
    &self,
    _: &PublishedRepository,
    revision: &ImmutableRevision,
    paths: &[FactoryRepositoryPath],
    _: u32,
  ) -> Result<BTreeMap<FactoryRepositoryPath, Vec<u8>>, RevisionResolutionError> {
    self.0.lock().unwrap().push(revision.clone());
    Ok(BTreeMap::from([(paths[0].clone(), b"base dependencies".to_vec())]))
  }

  async fn read_candidate_files(
    &self,
    _: &PublishedRepository,
    candidate: CandidateFileSource<'_>,
    paths: &[FactoryRepositoryPath],
    _: u32,
  ) -> Result<BTreeMap<FactoryRepositoryPath, Vec<u8>>, RevisionResolutionError> {
    self.0.lock().unwrap().push(candidate.revision.clone());
    if candidate.bundle != b"retained bundle" {
      return Err(RevisionResolutionError::Invalid);
    }
    Ok(BTreeMap::from([(paths[0].clone(), b"candidate dependencies".to_vec())]))
  }
}

#[test]
fn preparation_reads_the_exact_build_source_without_falling_back_from_a_candidate() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let (context, _) = super::super::factory_test_support::ordinary_context::context();
    let repository = context.repository.as_ref().unwrap();
    let base = ImmutableRevision::new("a".repeat(40)).unwrap();
    let revision = ImmutableRevision::new("b".repeat(40)).unwrap();
    let path = FactoryRepositoryPath::new("Cargo.lock").unwrap();
    let paths = [path.clone()];
    let revisions = Revisions::default();
    let lockfile_limit = 128;
    let baseline = read_environment_files(&revisions, repository, &base, None, &paths, lockfile_limit)
      .await
      .unwrap();
    assert_eq!(baseline[&path], b"base dependencies");

    let candidate = CandidateFileSource {
      base: &base,
      parent: &base,
      revision: &revision,
      bundle: b"retained bundle",
    };
    let files = read_environment_files(&revisions, repository, &base, Some(candidate), &paths, lockfile_limit)
      .await
      .unwrap();
    assert_eq!(files[&path], b"candidate dependencies");
    let damaged = CandidateFileSource {
      bundle: b"damaged bundle",
      ..candidate
    };
    assert!(
      read_environment_files(&revisions, repository, &base, Some(damaged), &paths, lockfile_limit)
        .await
        .is_err()
    );
    assert_eq!(*revisions.0.lock().unwrap(), [base, revision.clone(), revision]);
  });
}
