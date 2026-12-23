//! The released numeric interface of [`crate::mechanism`]: every quantity of a value is a plain number, or every one
//! is an [`Amount`]. New code should use the exact values of the parent module.
//!
//! Results follow Python's arithmetic on integers and floats, digit for digit.

use crate::error::{Error, Result};
use crate::json::Json;
use crate::values::Amount;
use num_bigint::BigInt;
use num_traits::{FromPrimitive, ToPrimitive, Zero};
use std::cmp::Ordering;

/// A Python `int` or `float`.
#[derive(Debug, Clone, PartialEq)]
pub enum Number {
    Int(BigInt),
    Float(f64),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Quantity {
    Number(Number),
    Amount(Amount),
}

#[derive(Debug, Clone, PartialEq)]
pub struct TreasuryEpoch {
    pub name: String,
    pub starting_balance: Quantity,
    pub inflows: Quantity,
    pub committed_outflows: Quantity,
    pub reserve_requirement: Quantity,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ResourceBudget {
    pub budget_id: String,
    pub funded: Quantity,
    pub compute: Quantity,
    pub storage: Quantity,
    pub api: Quantity,
    pub verifier: Quantity,
    pub retrieval: Quantity,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EarnPath {
    pub name: String,
    pub earned_credits: Quantity,
    pub minimum_agent_run_cost: Quantity,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CertificateCase {
    pub name: String,
    pub payment_offered: Quantity,
    pub verifier_accepted: bool,
    pub certificate_available: bool,
    pub challenge_failed: bool,
}

/// The numbers of the quantities, and whether they are amounts. All of them must be, or none.
fn numbers<const N: usize>(quantities: [&Quantity; N]) -> Result<([Number; N], bool)> {
    let is_amount = |quantity: &&Quantity| matches!(quantity, Quantity::Amount(_));
    let amounts = quantities.iter().filter(|one| is_amount(one)).count();
    if amounts != 0 && amounts != N {
        return Err(Error::wrong_type(
            "cannot mix legacy numeric quantities with Amount values",
        ));
    }
    let numbers = quantities.map(|quantity| match quantity {
        Quantity::Number(number) => number.clone(),
        Quantity::Amount(amount) => Number::Int(amount.atoms().into()),
    });
    Ok((numbers, amounts == N))
}

pub fn treasury_margin(epoch: &TreasuryEpoch) -> Result<Number> {
    let ([balance, inflows, outflows, reserve], _) = numbers([
        &epoch.starting_balance,
        &epoch.inflows,
        &epoch.committed_outflows,
        &epoch.reserve_requirement,
    ])?;
    balance.plus(&inflows)?.minus(&outflows)?.minus(&reserve)
}

pub fn treasury_solvent(epoch: &TreasuryEpoch) -> Result<bool> {
    Ok(treasury_margin(epoch)?
        .compare(&Number::zero())
        .is_some_and(Ordering::is_ge))
}

/// An amount for a budget of amounts, and a number for a budget of numbers.
pub fn resource_cost(budget: &ResourceBudget) -> Result<Quantity> {
    let (costs, are_amounts) = numbers([
        &budget.compute,
        &budget.storage,
        &budget.api,
        &budget.verifier,
        &budget.retrieval,
    ])?;
    match sum(&costs)? {
        Number::Int(total) if are_amounts => Amount::from_int(&total).map(Quantity::Amount),
        total => Ok(Quantity::Number(total)),
    }
}

pub fn resource_budget_covered(budget: &ResourceBudget) -> Result<bool> {
    let ([funded, costs @ ..], _) = numbers([
        &budget.funded,
        &budget.compute,
        &budget.storage,
        &budget.api,
        &budget.verifier,
        &budget.retrieval,
    ])?;
    Ok(funded.compare(&sum(&costs)?).is_some_and(Ordering::is_ge))
}

pub fn earn_margin(path: &EarnPath) -> Result<Number> {
    let ([earned, cost], _) = numbers([&path.earned_credits, &path.minimum_agent_run_cost])?;
    earned.minus(&cost)
}

#[must_use]
pub fn certificate_payable(case: &CertificateCase) -> bool {
    let offered = match &case.payment_offered {
        Quantity::Number(number) => number.compare(&Number::zero()).is_some_and(Ordering::is_gt),
        Quantity::Amount(amount) => *amount > Amount::ZERO,
    };
    offered && case.verifier_accepted && case.certificate_available && !case.challenge_failed
}

impl Number {
    fn zero() -> Self {
        Self::Int(BigInt::zero())
    }

    fn to_float(&self) -> Result<f64> {
        match self {
            Self::Float(value) => Ok(*value),
            Self::Int(value) => value
                .to_f64()
                .filter(|float| float.is_finite())
                .ok_or_else(|| Error::new("OverflowError", "int too large to convert to float")),
        }
    }

    fn plus(&self, other: &Self) -> Result<Self> {
        Ok(match (self, other) {
            (Self::Int(left), Self::Int(right)) => Self::Int(left + right),
            _ => Self::Float(self.to_float()? + other.to_float()?),
        })
    }

    fn minus(&self, other: &Self) -> Result<Self> {
        Ok(match (self, other) {
            (Self::Int(left), Self::Int(right)) => Self::Int(left - right),
            _ => Self::Float(self.to_float()? - other.to_float()?),
        })
    }

    /// Adds back what rounding lost, unless the sum had overflowed.
    fn restore(self, lost: f64) -> Self {
        match self {
            Self::Float(sum) if lost.is_finite() => Self::Float(sum + lost),
            total => total,
        }
    }

    fn fits_word(&self) -> bool {
        match self {
            Self::Int(value) => value.to_i64().is_some(),
            Self::Float(_) => true,
        }
    }

    /// The exact order, or nothing when one side is not a number.
    fn compare(&self, other: &Self) -> Option<Ordering> {
        match (self, other) {
            (Self::Int(left), Self::Int(right)) => Some(left.cmp(right)),
            (Self::Float(left), Self::Float(right)) => left.partial_cmp(right),
            (Self::Int(left), Self::Float(right)) => compare_exactly(left, *right),
            (Self::Float(left), Self::Int(right)) => {
                compare_exactly(right, *left).map(Ordering::reverse)
            }
        }
    }
}

fn compare_exactly(int: &BigInt, float: f64) -> Option<Ordering> {
    match BigInt::from_f64(float.trunc()) {
        Some(whole) => Some(int.cmp(&whole).then(0.0.partial_cmp(&float.fract())?)),
        None => 0.0.partial_cmp(&float),
    }
}

/// Python 3.12's `sum`: floats are added with Neumaier's compensation, until an integer or a whole total does not fit
/// 64 bits. From there on it adds the plain way.
fn sum(values: &[Number]) -> Result<Number> {
    let mut total = Number::zero();
    let mut lost = 0.0;
    let mut compensated = true;
    for value in values {
        if !value.fits_word() {
            compensated = false;
            total = total.restore(std::mem::take(&mut lost));
        }
        total = match (&total, value) {
            (Number::Float(so_far), Number::Float(next)) if compensated => {
                let sum = so_far + next;
                lost += if so_far.abs() >= next.abs() {
                    (so_far - sum) + next
                } else {
                    (next - sum) + so_far
                };
                Number::Float(sum)
            }
            _ => total.plus(value)?,
        };
        compensated = compensated && total.fits_word();
    }
    Ok(total.restore(lost))
}

impl From<Number> for Json {
    fn from(number: Number) -> Self {
        match number {
            Number::Int(value) => Self::Int(value),
            Number::Float(value) => Self::Float(value),
        }
    }
}
