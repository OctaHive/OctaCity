//! Validate the bounded read and translate the wire evidence to application facts.
use octacity_server_application::{
  PrCheckConclusion, PrCheckIdentity, PrCheckObservation, PrCheckObservedState, PrCheckReview, PrCheckRun,
  PrCheckWorkflow, ReconciledPrCheck, RequiredPrChecks, assess_pr_checks,
};
use octacity_work_source_protocol::review::{
  Check, CheckCoverage, CheckPage, CheckState, CheckWorkflowRun, Conclusion, Intent, Subject, WorkflowJobCheck,
  WorkflowJobsPage, WorkflowReview,
};
use std::{
  collections::{BTreeMap, BTreeSet},
  num::{NonZeroU32, NonZeroU64},
};

/// Required check assessments bound to the exact repository, review and head.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PrCheckReconciliation {
  /// Exact read scope, including the native repository and PR.
  pub subject: Subject,
  /// Commit read by every page of the observation.
  pub head: String,
  /// Only checks explicitly present in the required-check policy.
  pub required: BTreeMap<PrCheckIdentity, ReconciledPrCheck>,
}

/// A read that cannot support check reconciliation.
#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum PrCheckCoverageError {
  /// A page refers to a different read or exact head.
  #[error("pull request check scope changed")]
  ScopeMismatch,
  /// The pass does not establish a complete, consistent set of attempts.
  #[error("pull request check coverage is incomplete")]
  Incomplete,
}

/// Validates the shared scope and boundaries of a paged read before continuing.
struct PageSequence {
  subject: Subject,
  head: String,
  page_size: usize,
  total: Option<u64>,
  seen: u64,
  page_number: u32,
  complete: bool,
  cursors: BTreeSet<String>,
}

impl PageSequence {
  fn new(intent: &Intent) -> Result<Self, PrCheckCoverageError> {
    use PrCheckCoverageError::{Incomplete, ScopeMismatch};
    let head = intent.head.clone().ok_or(ScopeMismatch)?;
    if intent.cursor.is_some() || intent.validate().is_err() {
      return Err(Incomplete);
    }
    Ok(Self {
      subject: intent.subject(),
      head,
      page_size: usize::from(intent.max_items),
      total: None,
      seen: 0,
      page_number: 1,
      complete: false,
      cursors: BTreeSet::new(),
    })
  }

  fn accept(
    &mut self,
    subject: &Subject,
    head: &str,
    coverage: CheckCoverage,
    count: usize,
    next: Option<&str>,
  ) -> Result<(), PrCheckCoverageError> {
    use PrCheckCoverageError::{Incomplete, ScopeMismatch};
    if *subject != self.subject || head != self.head {
      return Err(ScopeMismatch);
    }
    let continuing = next.is_some();
    let seen = self.seen + count as u64;
    if self.complete
      || coverage.page.get() != self.page_number
      || self.total.is_some_and(|total| total != coverage.total_count)
      || count > self.page_size
      || (continuing && count != self.page_size)
      || (self.page_number > 1 && count == 0)
      || seen > coverage.total_count
      || (seen < coverage.total_count) != continuing
      || next.is_some_and(|cursor| !self.cursors.insert(cursor.into()))
    {
      return Err(Incomplete);
    }
    self.total = Some(coverage.total_count);
    self.seen = seen;
    self.page_number = self.page_number.checked_add(1).ok_or(Incomplete)?;
    self.complete = !continuing;
    Ok(())
  }
}

/// One bounded check pass, with job evidence indexed across all suites.
pub(super) struct PrCheckPass {
  pages: PageSequence,
  checks: BTreeMap<String, Check>,
  job_ids: BTreeSet<NonZeroU64>,
  job_checks: BTreeMap<String, LinkedJobCheck>,
  suite_runs: BTreeMap<String, Option<CheckWorkflowRun>>,
}

impl PrCheckPass {
  pub(super) fn new(intent: &Intent) -> Result<Self, PrCheckCoverageError> {
    Ok(Self {
      pages: PageSequence::new(intent)?,
      checks: BTreeMap::new(),
      job_ids: BTreeSet::new(),
      job_checks: BTreeMap::new(),
      suite_runs: BTreeMap::new(),
    })
  }

  pub(super) fn push(&mut self, page: CheckPage) -> Result<Option<String>, PrCheckCoverageError> {
    use PrCheckCoverageError::Incomplete;
    self.pages.accept(
      &page.subject,
      &page.head,
      page.coverage.ok_or(Incomplete)?,
      page.items.len(),
      page.next_cursor.as_deref(),
    )?;
    for check in page.items {
      if check.attempt.is_none() || self.checks.insert(check.id.clone(), check).is_some() {
        return Err(Incomplete);
      }
    }
    Ok(page.next_cursor)
  }

  pub(super) fn suites(&self) -> BTreeSet<String> {
    self
      .checks
      .values()
      .filter_map(|check| suite(check).map(str::to_owned))
      .collect()
  }

  pub(super) fn push_jobs(
    &mut self,
    jobs: &mut PrCheckJobs,
    page: WorkflowJobsPage,
  ) -> Result<Option<String>, PrCheckCoverageError> {
    use PrCheckCoverageError::{Incomplete, ScopeMismatch};
    if page.suite_id != jobs.suite_id {
      return Err(ScopeMismatch);
    }
    if jobs.pages.total.is_some() && jobs.run != page.run {
      return Err(Incomplete);
    }
    jobs.pages.accept(
      &page.subject,
      &page.head,
      page.coverage,
      page.items.len(),
      page.next_cursor.as_deref(),
    )?;
    jobs.run = page.run;
    for job in page.items {
      if !self.job_ids.insert(job.id) {
        return Err(Incomplete);
      }
      if let Some(WorkflowJobCheck { id, name, attempt }) = job.check {
        let link = LinkedJobCheck {
          suite_id: page.suite_id.clone(),
          name,
          attempt,
        };
        if self.job_checks.insert(id, link).is_some() {
          return Err(Incomplete);
        }
      }
    }
    Ok(page.next_cursor)
  }

  pub(super) fn add_jobs(&mut self, jobs: PrCheckJobs) -> Result<(), PrCheckCoverageError> {
    if !jobs.pages.complete {
      return Err(PrCheckCoverageError::Incomplete);
    }
    if self.suite_runs.insert(jobs.suite_id, jobs.run).is_some() {
      return Err(PrCheckCoverageError::Incomplete);
    }
    Ok(())
  }

  pub(super) fn finish(self, policy: &RequiredPrChecks) -> Result<PrCheckReconciliation, PrCheckCoverageError> {
    if !self.pages.complete
      || self
        .checks
        .values()
        .filter_map(suite)
        .any(|suite| !self.suite_runs.contains_key(suite))
    {
      return Err(PrCheckCoverageError::Incomplete);
    }
    let observations = self.checks.values().map(|check| {
      let workflow = self
        .job_checks
        .get(&check.id)
        .filter(|job| job.matches(check))
        .and_then(|job| self.workflow(job));
      observation(check, workflow)
    });
    let runs = self.suite_runs.values().flatten().map(observed_run);
    // Jobs can already contain a retry whose check was absent from the first read.
    let unmatched = self.job_checks.iter().filter_map(|(id, job)| {
      if self.checks.get(id).is_some_and(|check| job.matches(check)) {
        return None;
      }
      Some(PrCheckObservation {
        id,
        name: &job.name,
        producer_id: None,
        workflow: Some(self.workflow(job)?),
        state: PrCheckObservedState::Unknown,
      })
    });
    let required = assess_pr_checks(runs, observations.chain(unmatched), policy);
    Ok(PrCheckReconciliation {
      subject: self.pages.subject,
      head: self.pages.head,
      required,
    })
  }

  fn workflow(&self, job: &LinkedJobCheck) -> Option<PrCheckWorkflow<'_>> {
    Some(PrCheckWorkflow {
      run: observed_run(self.suite_runs.get(&job.suite_id)?.as_ref()?),
      run_attempt: job.attempt,
    })
  }
}

fn suite(check: &Check) -> Option<&str> {
  check.attempt.as_ref()?.suite_id.as_deref()
}

/// Tracks pagination and the verified run for one suite's Jobs response.
pub(super) struct PrCheckJobs {
  pages: PageSequence,
  suite_id: String,
  run: Option<CheckWorkflowRun>,
}

impl PrCheckJobs {
  pub(super) fn new(intent: &Intent, suite_id: String) -> Result<Self, PrCheckCoverageError> {
    Ok(Self {
      pages: PageSequence::new(intent)?,
      suite_id,
      run: None,
    })
  }
}

struct LinkedJobCheck {
  suite_id: String,
  name: String,
  attempt: Option<NonZeroU32>,
}

impl LinkedJobCheck {
  fn matches(&self, check: &Check) -> bool {
    suite(check) == Some(self.suite_id.as_str()) && check.name == self.name
  }
}

fn observed_run(run: &CheckWorkflowRun) -> PrCheckRun<'_> {
  PrCheckRun {
    workflow_id: &run.workflow_id,
    event: &run.event,
    review: match run.review {
      WorkflowReview::Current => PrCheckReview::Current,
      WorkflowReview::Other => PrCheckReview::Other,
      WorkflowReview::Unknown => PrCheckReview::Unknown,
    },
    number: run.number,
  }
}

fn observation<'a>(check: &'a Check, workflow: Option<PrCheckWorkflow<'a>>) -> PrCheckObservation<'a> {
  let conclusion = match check.conclusion {
    Some(Conclusion::Success) => Some(PrCheckConclusion::Passed),
    Some(Conclusion::Failure) => Some(PrCheckConclusion::Failed),
    Some(Conclusion::TimedOut) => Some(PrCheckConclusion::TimedOut),
    Some(Conclusion::Skipped) => Some(PrCheckConclusion::Skipped),
    Some(Conclusion::Cancelled) => Some(PrCheckConclusion::Cancelled),
    _ => None,
  };
  PrCheckObservation {
    id: &check.id,
    name: &check.name,
    producer_id: check.producer_id.as_deref(),
    workflow,
    state: match check.state {
      CheckState::Pending => PrCheckObservedState::Pending,
      CheckState::Running => PrCheckObservedState::Running,
      CheckState::Completed => PrCheckObservedState::Completed(conclusion),
      CheckState::Unknown => PrCheckObservedState::Unknown,
    },
  }
}

#[cfg(test)]
#[path = "pr_check_reconciliation_tests.rs"]
mod tests;
