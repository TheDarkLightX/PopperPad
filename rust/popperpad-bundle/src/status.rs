use serde::Serialize;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Exact,
    Provisional,
    Missing,
    Refused,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    ByteIntegrity,
    StatementMismatch,
    WrapperMismatch,
    ForbiddenAxiom,
    ResultMismatch,
    IncompleteCoverage,
    ReceiptInvalid,
    DependencyMissing,
    ReplayNotPerformed,
    ReplayVerified,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct Decision {
    pub status: Status,
    pub reason: Reason,
}

/// False failure guards denote known failures. Availability and replay require
/// positive observations and default to false before the reader checks them.
#[derive(Clone, Copy, Debug)]
pub struct Checks {
    pub integrity: bool,
    pub statement: bool,
    pub wrapper: bool,
    pub axioms: bool,
    pub result: bool,
    pub coverage: bool,
    pub receipt: bool,
    pub available: bool,
    pub replayed: bool,
}

impl Default for Checks {
    fn default() -> Self {
        Self {
            integrity: true,
            statement: true,
            wrapper: true,
            axioms: true,
            result: true,
            coverage: true,
            receipt: true,
            available: false,
            replayed: false,
        }
    }
}

pub const REFUSALS: [Reason; 7] = [
    Reason::ByteIntegrity,
    Reason::StatementMismatch,
    Reason::WrapperMismatch,
    Reason::ForbiddenAxiom,
    Reason::ResultMismatch,
    Reason::IncompleteCoverage,
    Reason::ReceiptInvalid,
];

/// Number of outcomes including availability and replay, as in status.zal.
pub const CHECK_COUNT: usize = REFUSALS.len() + 2;

impl Checks {
    pub fn from_vector(bits: [bool; CHECK_COUNT]) -> Self {
        let [integrity, statement, wrapper, axioms, result, coverage, receipt, available, replayed] =
            bits;
        Self {
            integrity,
            statement,
            wrapper,
            axioms,
            result,
            coverage,
            receipt,
            available,
            replayed,
        }
    }

    pub(crate) fn record_failure(&mut self, reason: Reason) {
        match reason {
            Reason::ByteIntegrity => self.integrity = false,
            Reason::StatementMismatch => self.statement = false,
            Reason::WrapperMismatch => self.wrapper = false,
            Reason::ForbiddenAxiom => self.axioms = false,
            Reason::ResultMismatch => self.result = false,
            Reason::IncompleteCoverage => self.coverage = false,
            Reason::ReceiptInvalid => self.receipt = false,
            Reason::DependencyMissing => self.available = false,
            Reason::ReplayNotPerformed | Reason::ReplayVerified => {}
        }
    }
}

pub fn decide(checks: Checks) -> Decision {
    use Reason::*;
    use Status::*;

    let hard_checks = [
        checks.integrity,
        checks.statement,
        checks.wrapper,
        checks.axioms,
        checks.result,
        checks.coverage,
        checks.receipt,
    ];
    if let Some(reason) = hard_checks
        .into_iter()
        .zip(REFUSALS)
        .find_map(|(ok, reason)| if ok { None } else { Some(reason) })
    {
        return Decision {
            status: Refused,
            reason,
        };
    }
    let (status, reason) = match (checks.available, checks.replayed) {
        (false, _) => (Missing, DependencyMissing),
        (true, false) => (Provisional, ReplayNotPerformed),
        (true, true) => (Exact, ReplayVerified),
    };
    Decision { status, reason }
}
