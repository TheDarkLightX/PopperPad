//! Pure PopperPad decisions. The private transitions are emitted by ZenoFCIS.
//! Their Boolean inputs describe local observations, never authority from a peer.
#[path = "generated/gate.rs"]
mod gate;
#[path = "generated/service.rs"]
mod service;
#[path = "generated/verdict.rs"]
mod verdict;

/// A broken generated ABI is a technical failure, distinct from a refusal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidTransition;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Intent {
    Prove,
    Refute,
}

impl Intent {
    #[must_use]
    pub fn applies(self, verdict_on_pass: &str) -> bool {
        matches!(
            (self, verdict_on_pass),
            (Self::Prove, "support") | (Self::Refute, "refute")
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Inconclusive,
    Pass,
    Fail,
}

/// A summary of a sequence, independent of order and repeated categories.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Evidence {
    passed: bool,
    failed: bool,
    inconclusive: bool,
}

impl Evidence {
    #[must_use]
    pub fn observe(mut self, category: Verdict) -> Self {
        match category {
            Verdict::Pass => self.passed = true,
            Verdict::Fail => self.failed = true,
            Verdict::Inconclusive => self.inconclusive = true,
        }
        self
    }

    pub fn decide(self, intent: Intent) -> Result<Verdict, InvalidTransition> {
        match verdict::transition(&[
            i128::from(intent == Intent::Refute),
            i128::from(self.passed),
            i128::from(self.failed),
            i128::from(self.inconclusive),
        ]) {
            Some([0]) => Ok(Verdict::Inconclusive),
            Some([1]) => Ok(Verdict::Pass),
            Some([2]) => Ok(Verdict::Fail),
            _ => Err(InvalidTransition),
        }
    }
}

/// Only reachable states can be represented. Stopped stays stopped.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Gate {
    #[default]
    Hold = 0,
    FirstClear = 1,
    Ready = 2,
    Stopped = 3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Control {
    Disabled = 0,
    Paused = 1,
    Enabled = 2,
}

impl Control {
    #[must_use]
    pub fn from_local(value: &str) -> Self {
        match value {
            "enabled" => Self::Enabled,
            "paused" => Self::Paused,
            _ => Self::Disabled,
        }
    }
}

impl Gate {
    /// A clear poll requires a positive observation. Missing readings reset the streak.
    pub fn poll(
        self,
        control: Control,
        live: bool,
        clear: Option<bool>,
    ) -> Result<Self, InvalidTransition> {
        match gate::transition(&[
            self as i128,
            control as i128,
            i128::from(live),
            i128::from(clear == Some(true)),
        ]) {
            Some([0]) => Ok(Self::Hold),
            Some([1]) => Ok(Self::FirstClear),
            Some([2]) => Ok(Self::Ready),
            Some([3]) => Ok(Self::Stopped),
            _ => Err(InvalidTransition),
        }
    }

    #[must_use]
    pub fn permitted(self) -> bool {
        self == Self::Ready
    }
}

pub const MAX_UNITS: u64 = (1 << 53) - 1;
pub const MAX_PRICE: u64 = 1 << 32;

/// Inputs to the service decision after checking identity, receipts and the
/// original serialized journal. The caller must acquire these facts locally.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JournalFacts {
    pub original: bool,
    pub repeated: bool,
    pub verified: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServiceError {
    OutOfRange,
    InvalidTransition,
}

/// A plan only. Persist a new charge and its exact delivery in one transaction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServicePlan {
    Refuse { spent: u64 },
    Replay { spent: u64 },
    Charge { next_spent: u64, remaining: u64 },
}

/// A price of zero is representable. It cannot fund a new service but an
/// existing checked delivery can still be replayed at the original balance.
pub fn service_plan(
    credit: u64,
    spent: u64,
    price: u64,
    facts: JournalFacts,
) -> Result<ServicePlan, ServiceError> {
    if credit > MAX_UNITS || spent > MAX_UNITS || price > MAX_PRICE {
        return Err(ServiceError::OutOfRange);
    }
    let next_spent = spent.checked_add(price).ok_or(ServiceError::OutOfRange)?;
    match service::transition(&[
        i128::from(facts.original),
        i128::from(facts.repeated),
        i128::from(facts.verified),
        i128::from(spent <= credit),
        i128::from(price > 0),
        i128::from(next_spent <= credit),
    ]) {
        Some([0]) => Ok(ServicePlan::Refuse { spent }),
        Some([1]) => Ok(ServicePlan::Replay { spent }),
        Some([2]) => Ok(ServicePlan::Charge {
            next_spent,
            remaining: credit
                .checked_sub(next_spent)
                .ok_or(ServiceError::InvalidTransition)?,
        }),
        _ => Err(ServiceError::InvalidTransition),
    }
}
