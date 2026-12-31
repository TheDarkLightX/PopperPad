//! Exact guards of the economic mechanism: solvency, funded budgets, payable certificates and the truth boundary.
//!
//! [`legacy`] answers the same questions for the plain numbers of the first released interface.

pub mod legacy;

use crate::error::Result;
use crate::graph::require_strings;
use crate::values::Amount;
use num_bigint::BigInt;
use num_traits::Signed;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreasuryEpoch {
    name: String,
    starting_balance: Amount,
    inflows: Amount,
    committed_outflows: Amount,
    reserve_requirement: Amount,
}

impl TreasuryEpoch {
    pub fn new(
        name: &str,
        starting_balance: Amount,
        inflows: Amount,
        committed_outflows: Amount,
        reserve_requirement: Amount,
    ) -> Result<Self> {
        require_strings(&[("name", name)])?;
        Ok(Self {
            name: name.to_owned(),
            starting_balance,
            inflows,
            committed_outflows,
            reserve_requirement,
        })
    }

    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourceBudget {
    budget_id: String,
    funded: Amount,
    costs: ResourceCosts,
}

/// What each kind of resource costs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResourceCosts {
    pub compute: Amount,
    pub storage: Amount,
    pub api: Amount,
    pub verifier: Amount,
    pub retrieval: Amount,
}

impl ResourceBudget {
    pub fn new(budget_id: &str, funded: Amount, costs: ResourceCosts) -> Result<Self> {
        require_strings(&[("budget_id", budget_id)])?;
        Ok(Self {
            budget_id: budget_id.to_owned(),
            funded,
            costs,
        })
    }

    #[must_use]
    pub fn budget_id(&self) -> &str {
        &self.budget_id
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EarnPath {
    name: String,
    earned_credits: Amount,
    minimum_agent_run_cost: Amount,
}

impl EarnPath {
    pub fn new(name: &str, earned_credits: Amount, minimum_agent_run_cost: Amount) -> Result<Self> {
        require_strings(&[("name", name)])?;
        Ok(Self {
            name: name.to_owned(),
            earned_credits,
            minimum_agent_run_cost,
        })
    }

    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CertificateCase {
    name: String,
    payment_offered: Amount,
    verifier_accepted: bool,
    certificate_available: bool,
    challenge_failed: bool,
}

impl CertificateCase {
    pub fn new(
        name: &str,
        payment_offered: Amount,
        verifier_accepted: bool,
        certificate_available: bool,
        challenge_failed: bool,
    ) -> Result<Self> {
        require_strings(&[("name", name)])?;
        Ok(Self {
            name: name.to_owned(),
            payment_offered,
            verifier_accepted,
            certificate_available,
            challenge_failed,
        })
    }

    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TruthBoundaryInputs {
    pub stake_changed: bool,
    pub verifier_result_changed: bool,
    pub local_status_inputs_changed: bool,
    pub status_changed: bool,
}

/// What is left after the outflows and the reserve. It is negative when they are not covered.
#[must_use]
pub fn treasury_margin(epoch: &TreasuryEpoch) -> BigInt {
    exact(epoch.starting_balance) + exact(epoch.inflows)
        - exact(epoch.committed_outflows)
        - exact(epoch.reserve_requirement)
}

#[must_use]
pub fn treasury_solvent(epoch: &TreasuryEpoch) -> bool {
    !treasury_margin(epoch).is_negative()
}

pub fn resource_cost(budget: &ResourceBudget) -> Result<Amount> {
    let costs = &budget.costs;
    costs
        .compute
        .plus(costs.storage)?
        .plus(costs.api)?
        .plus(costs.verifier)?
        .plus(costs.retrieval)
}

pub fn resource_budget_covered(budget: &ResourceBudget) -> Result<bool> {
    Ok(budget.funded >= resource_cost(budget)?)
}

#[must_use]
pub fn earn_margin(path: &EarnPath) -> BigInt {
    exact(path.earned_credits) - exact(path.minimum_agent_run_cost)
}

#[must_use]
pub fn certificate_payable(case: &CertificateCase) -> bool {
    case.payment_offered > Amount::ZERO
        && case.verifier_accepted
        && case.certificate_available
        && !case.challenge_failed
}

/// A status may change only when a verifier result or a local status input changed. Stake alone never changes it.
#[must_use]
pub const fn truth_boundary_holds(inputs: TruthBoundaryInputs) -> bool {
    !inputs.status_changed || inputs.verifier_result_changed || inputs.local_status_inputs_changed
}

fn exact(amount: Amount) -> BigInt {
    amount.atoms().into()
}
