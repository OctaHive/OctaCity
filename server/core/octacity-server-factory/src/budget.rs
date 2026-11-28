use serde::{Deserialize, Serialize};

use crate::FactoryError;

/// Maximum Stage Attempts allowed by one immutable hard budget.
pub const MAX_FACTORY_ATTEMPTS: u32 = 1_000;
/// Maximum elapsed duration allowed by one immutable hard budget.
pub const MAX_FACTORY_ELAPSED_MILLIS: u64 = 365 * 24 * 60 * 60 * 1_000;
/// Maximum model tokens allowed by one immutable hard budget.
pub const MAX_FACTORY_TOKENS: u64 = 1_000_000_000;
/// Maximum cost allowed by one immutable hard budget, in millionths of the configured currency unit.
pub const MAX_FACTORY_COST_MICRO_UNITS: u64 = 1_000_000_000_000;
/// Maximum output bytes allowed by one immutable hard budget.
pub const MAX_FACTORY_OUTPUT_BYTES: u64 = 1024 * 1024 * 1024 * 1024;

/// Independently enforced category in a Factory hard budget.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BudgetResource {
  /// Stage or call attempts.
  Attempts,
  /// Elapsed wall-clock milliseconds.
  ElapsedTime,
  /// Model tokens.
  Tokens,
  /// Provider cost in millionths of an operator-defined currency unit.
  Cost,
  /// Published output bytes.
  OutputBytes,
}

impl BudgetResource {
  /// Closed vocabulary shared by enforcement and the public diagnostic contract.
  pub const ALL: [Self; 5] = [
    Self::Attempts,
    Self::ElapsedTime,
    Self::Tokens,
    Self::Cost,
    Self::OutputBytes,
  ];
  /// Returns the canonical stable representation used by durable action identities.
  #[must_use]
  pub const fn as_str(self) -> &'static str {
    match self {
      Self::Attempts => "attempts",
      Self::ElapsedTime => "elapsed_time",
      Self::Tokens => "tokens",
      Self::Cost => "cost",
      Self::OutputBytes => "output_bytes",
    }
  }
}

/// A requested resource allowance rejected by its enclosing hard budget.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BudgetCeilingViolation {
  /// First independently enforced dimension above its enclosing ceiling.
  pub resource: BudgetResource,
  /// Operator-requested amount in that dimension's native unit.
  pub requested: u64,
  /// Applicable enclosing maximum, without normalization.
  pub maximum: u64,
}

/// Measured overrun of an immutable execution budget, in the resource's native unit.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BudgetUsageExceeded {
  /// First exceeded dimension, in the same order used by enforcement.
  pub resource: BudgetResource,
  /// Verified consumption; unknown monetary cost contributes only its known subtotal.
  pub actual: u64,
  /// Frozen execution limit, including any selected-profile narrowing.
  pub limit: u64,
}

/// Immutable hard limits for one bounded Factory scope.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(try_from = "BudgetLimitWire")]
pub struct BudgetLimit {
  max_attempts: u32,
  max_elapsed_millis: u64,
  max_tokens: u64,
  max_cost_micro_units: u64,
  max_output_bytes: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BudgetLimitWire {
  max_attempts: u32,
  max_elapsed_millis: u64,
  max_tokens: u64,
  max_cost_micro_units: u64,
  max_output_bytes: u64,
}

impl TryFrom<BudgetLimitWire> for BudgetLimit {
  type Error = FactoryError;

  fn try_from(wire: BudgetLimitWire) -> Result<Self, Self::Error> {
    Self::new(
      wire.max_attempts,
      wire.max_elapsed_millis,
      wire.max_tokens,
      wire.max_cost_micro_units,
      wire.max_output_bytes,
    )
  }
}

impl BudgetLimit {
  /// Constructs finite bounds within product safety ceilings.
  /// Attempts and elapsed time are positive; zero consumable allowances prohibit usage.
  pub fn new(
    max_attempts: u32,
    max_elapsed_millis: u64,
    max_tokens: u64,
    max_cost_micro_units: u64,
    max_output_bytes: u64,
  ) -> Result<Self, FactoryError> {
    validate_limit(
      max_attempts.into(),
      MAX_FACTORY_ATTEMPTS.into(),
      BudgetResource::Attempts,
    )?;
    validate_limit(
      max_elapsed_millis,
      MAX_FACTORY_ELAPSED_MILLIS,
      BudgetResource::ElapsedTime,
    )?;
    validate_limit(max_tokens, MAX_FACTORY_TOKENS, BudgetResource::Tokens)?;
    validate_limit(max_cost_micro_units, MAX_FACTORY_COST_MICRO_UNITS, BudgetResource::Cost)?;
    validate_limit(max_output_bytes, MAX_FACTORY_OUTPUT_BYTES, BudgetResource::OutputBytes)?;
    Ok(Self {
      max_attempts,
      max_elapsed_millis,
      max_tokens,
      max_cost_micro_units,
      max_output_bytes,
    })
  }

  /// Maximum attempts.
  #[must_use]
  pub const fn max_attempts(self) -> u32 {
    self.max_attempts
  }

  /// Maximum elapsed milliseconds.
  #[must_use]
  pub const fn max_elapsed_millis(self) -> u64 {
    self.max_elapsed_millis
  }

  /// Maximum model tokens.
  #[must_use]
  pub const fn max_tokens(self) -> u64 {
    self.max_tokens
  }

  /// Maximum provider cost in millionths of the configured currency unit.
  #[must_use]
  pub const fn max_cost_micro_units(self) -> u64 {
    self.max_cost_micro_units
  }

  /// Maximum output bytes.
  #[must_use]
  pub const fn max_output_bytes(self) -> u64 {
    self.max_output_bytes
  }

  /// Reports whether every limit fits within an enclosing hard budget.
  #[must_use]
  pub const fn fits_within(self, enclosing: Self) -> bool {
    self.first_excess(enclosing).is_none()
  }
  /// Uses the same comparison as enforcement to explain an oversized request.
  #[must_use]
  pub const fn first_excess(self, enclosing: Self) -> Option<BudgetCeilingViolation> {
    let dimensions = [
      (
        BudgetResource::Attempts,
        self.max_attempts as u64,
        enclosing.max_attempts as u64,
      ),
      (
        BudgetResource::ElapsedTime,
        self.max_elapsed_millis,
        enclosing.max_elapsed_millis,
      ),
      (BudgetResource::Tokens, self.max_tokens, enclosing.max_tokens),
      (
        BudgetResource::Cost,
        self.max_cost_micro_units,
        enclosing.max_cost_micro_units,
      ),
      (
        BudgetResource::OutputBytes,
        self.max_output_bytes,
        enclosing.max_output_bytes,
      ),
    ];
    let mut index = 0;
    while index < dimensions.len() {
      let (resource, requested, maximum) = dimensions[index];
      if requested > maximum {
        return Some(BudgetCeilingViolation {
          resource,
          requested,
          maximum,
        });
      }
      index += 1;
    }
    None
  }
}

/// Monotonic usage measured against an immutable [`BudgetLimit`].
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BudgetUsage {
  /// Attempts already consumed.
  pub attempts: u32,
  /// Elapsed milliseconds already consumed.
  pub elapsed_millis: u64,
  /// Model tokens already consumed.
  pub tokens: u64,
  /// Measured provider cost subtotal and any explicitly unpriced operations.
  /// Unknown monetary cost never removes token, time or known-cost limits.
  pub cost_micro_units: crate::BudgetCost,
  /// Output bytes already published.
  pub output_bytes: u64,
}

impl BudgetUsage {
  /// Removes already charged resources from a reservation or computes a monotonic journal delta.
  #[must_use]
  pub fn checked_sub(self, other: Self) -> Option<Self> {
    Some(Self {
      attempts: self.attempts.checked_sub(other.attempts)?,
      elapsed_millis: self.elapsed_millis.checked_sub(other.elapsed_millis)?,
      tokens: self.tokens.checked_sub(other.tokens)?,
      cost_micro_units: self.cost_micro_units.checked_sub(other.cost_micro_units)?,
      output_bytes: self.output_bytes.checked_sub(other.output_bytes)?,
    })
  }
  /// Adds all resource counters, rejecting overflow before any budget check.
  #[must_use]
  pub fn checked_add(self, other: Self) -> Option<Self> {
    Some(Self {
      attempts: self.attempts.checked_add(other.attempts)?,
      elapsed_millis: self.elapsed_millis.checked_add(other.elapsed_millis)?,
      tokens: self.tokens.checked_add(other.tokens)?,
      cost_micro_units: self.cost_micro_units.checked_add(other.cost_micro_units)?,
      output_bytes: self.output_bytes.checked_add(other.output_bytes)?,
    })
  }

  /// Explains the first measured overrun using the same comparison as enforcement.
  #[must_use]
  pub fn first_exceeded(self, limit: BudgetLimit) -> Option<BudgetUsageExceeded> {
    [
      (
        BudgetResource::Attempts,
        u64::from(self.attempts),
        u64::from(limit.max_attempts),
      ),
      (
        BudgetResource::ElapsedTime,
        self.elapsed_millis,
        limit.max_elapsed_millis,
      ),
      (BudgetResource::Tokens, self.tokens, limit.max_tokens),
      (
        BudgetResource::Cost,
        self.cost_micro_units.known_micro_units(),
        limit.max_cost_micro_units,
      ),
      (BudgetResource::OutputBytes, self.output_bytes, limit.max_output_bytes),
    ]
    .into_iter()
    .find_map(|(resource, actual, limit)| {
      (actual > limit).then_some(BudgetUsageExceeded {
        resource,
        actual,
        limit,
      })
    })
  }

  /// Validates usage against every hard limit.
  pub fn validate(self, limit: BudgetLimit) -> Result<Self, FactoryError> {
    if let Some(exceeded) = self.first_exceeded(limit) {
      return Err(FactoryError::BudgetExceeded {
        resource: exceeded.resource,
      });
    }
    Ok(self)
  }
}

fn validate_limit(value: u64, ceiling: u64, resource: BudgetResource) -> Result<(), FactoryError> {
  if (value == 0 && matches!(resource, BudgetResource::Attempts | BudgetResource::ElapsedTime)) || value > ceiling {
    return Err(FactoryError::InvalidBudget { resource });
  }
  Ok(())
}

#[cfg(test)]
mod tests {
  use super::*;

  fn limit() -> BudgetLimit {
    BudgetLimit::new(2, 1_000, 10, 20, 30).expect("fixture budget is valid")
  }

  #[test]
  fn rejects_zero_and_excessive_hard_limits() {
    assert_eq!(
      BudgetLimit::new(0, 1, 1, 1, 1),
      Err(FactoryError::InvalidBudget {
        resource: BudgetResource::Attempts,
      })
    );
    assert_eq!(
      BudgetLimit::new(1, 1, MAX_FACTORY_TOKENS + 1, 1, 1),
      Err(FactoryError::InvalidBudget {
        resource: BudgetResource::Tokens,
      })
    );
  }

  #[test]
  fn rejects_usage_above_any_hard_limit() {
    assert_eq!(
      BudgetUsage {
        attempts: 3,
        ..BudgetUsage::default()
      }
      .validate(limit()),
      Err(FactoryError::BudgetExceeded {
        resource: BudgetResource::Attempts,
      })
    );
  }

  #[test]
  fn explains_measured_overrun_using_the_same_comparison_as_enforcement() {
    let ceiling = BudgetLimit::new(1, 3_600_000, 3_000_000, 20, 30).unwrap();
    let usage = BudgetUsage {
      tokens: 3_200_093,
      cost_micro_units: crate::BudgetCost::unknown(),
      ..Default::default()
    };
    let excess = usage.first_exceeded(ceiling).unwrap();
    assert_eq!(
      serde_json::to_value(excess).unwrap(),
      serde_json::json!({
        "resource": "tokens", "actual": 3_200_093, "limit": 3_000_000
      })
    );
    assert_eq!(
      usage.validate(ceiling),
      Err(FactoryError::BudgetExceeded {
        resource: excess.resource
      })
    );
    assert!(
      BudgetUsage {
        tokens: 3_000_000,
        ..usage
      }
      .first_exceeded(ceiling)
      .is_none()
    );
    assert_eq!(
      BudgetUsage {
        elapsed_millis: 3_600_001,
        ..usage
      }
      .first_exceeded(ceiling)
      .unwrap()
      .resource,
      BudgetResource::ElapsedTime
    );
  }

  #[test]
  fn overflowing_usage_is_rejected_for_every_resource() {
    let increment = BudgetUsage {
      attempts: 1,
      elapsed_millis: 1,
      tokens: 1,
      cost_micro_units: 1.into(),
      output_bytes: 1,
    };
    for saturated in [
      BudgetUsage {
        attempts: u32::MAX,
        ..BudgetUsage::default()
      },
      BudgetUsage {
        elapsed_millis: u64::MAX,
        ..BudgetUsage::default()
      },
      BudgetUsage {
        tokens: u64::MAX,
        ..BudgetUsage::default()
      },
      BudgetUsage {
        cost_micro_units: u64::MAX.into(),
        ..BudgetUsage::default()
      },
      BudgetUsage {
        output_bytes: u64::MAX,
        ..BudgetUsage::default()
      },
    ] {
      assert!(saturated.checked_add(increment).is_none());
    }
  }

  #[test]
  fn nested_budgets_cannot_exceed_their_enclosing_limit() {
    let enclosing = BudgetLimit::new(2, 2_000, 20, 40, 60).expect("fixture budget is valid");
    assert!(limit().fits_within(enclosing));
    assert!(!enclosing.fits_within(limit()));
  }
}
