use super::*;
use octacity_work_source_protocol::review::{CheckAttempt, CheckCoverage};
use std::num::NonZeroU32;

fn intent() -> Intent {
  serde_json::from_value(serde_json::json!({
    "read_id":"11".repeat(32),
    "configuration_digest":"22".repeat(32),
    "resource":{
      "resource_id":"1234","resource_locator":"owner/repo",
      "credential":{"class":"vcs_read","handle":"review-read"}
    },
    "item_id":"23","head":"a".repeat(40),
    "network_hosts":["api.github.com"],"cursor":null,"max_items":2,"max_page_bytes":4096
  }))
  .unwrap()
}

fn page(intent: &Intent, number: u32, total: u64, ids: &[&str], cursor: Option<&str>) -> CheckPage {
  CheckPage {
    subject: intent.subject(),
    head: intent.head.clone().unwrap(),
    items: ids
      .iter()
      .map(|id| Check {
        id: (*id).into(),
        name: "test".into(),
        producer: None,
        producer_id: None,
        attempt: Some(CheckAttempt {
          suite_id: None,
          started_at_micros: None,
          completed_at_micros: None,
        }),
        state: CheckState::Completed,
        conclusion: Some(Conclusion::Success),
        url: None,
      })
      .collect(),
    coverage: Some(CheckCoverage {
      page: NonZeroU32::new(number).unwrap(),
      total_count: total,
    }),
    next_cursor: cursor.map(str::to_owned),
  }
}

#[test]
fn rejects_a_page_for_a_different_scope() {
  let intent = intent();
  let first = page(&intent, 1, 3, &["90", "50"], Some("next"));
  let last = page(&intent, 2, 3, &["3"], None);
  let mut wrong_head = last.clone();
  wrong_head.head = "b".repeat(40);
  let mut wrong_repo = last.clone();
  wrong_repo.subject.resource_id = "1240".into();
  let mut different_read = last;
  different_read.subject.read_id = "bb".repeat(32);
  for unrelated in [wrong_head, wrong_repo, different_read] {
    let mut pass = PrCheckPass::new(&intent).unwrap();
    pass.push(first.clone()).unwrap();
    assert_eq!(pass.push(unrelated), Err(PrCheckCoverageError::ScopeMismatch));
  }
}

#[test]
fn a_pass_requires_every_page_and_a_consistent_terminal_page() {
  let intent = intent();
  let first = page(&intent, 1, 3, &["90", "50"], Some("next"));
  let last = page(&intent, 2, 3, &["3"], None);
  let mut legacy = page(&intent, 1, 1, &["90"], None);
  legacy.coverage = None;
  for invalid in [last, legacy, page(&intent, 1, 2, &["90", "50"], Some("impossible"))] {
    assert_eq!(
      PrCheckPass::new(&intent).unwrap().push(invalid),
      Err(PrCheckCoverageError::Incomplete)
    );
  }
  let policy = RequiredPrChecks::new();
  assert_eq!(
    PrCheckPass::new(&intent).unwrap().finish(&policy),
    Err(PrCheckCoverageError::Incomplete)
  );
  let mut pass = PrCheckPass::new(&intent).unwrap();
  pass.push(first.clone()).unwrap();
  assert_eq!(pass.finish(&policy), Err(PrCheckCoverageError::Incomplete));
  for invalid in [page(&intent, 2, 3, &["90"], None), page(&intent, 2, 4, &["3"], None)] {
    let mut pass = PrCheckPass::new(&intent).unwrap();
    pass.push(first.clone()).unwrap();
    assert_eq!(pass.push(invalid), Err(PrCheckCoverageError::Incomplete));
  }
}
