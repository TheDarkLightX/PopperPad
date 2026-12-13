//! A boundary only. All product decisions live in popperpad-core.
#![forbid(unsafe_code)]

use popperpad_core::decisions::{
    service_plan, Control, Evidence, Gate as State, Intent, JournalFacts, ServiceError,
    ServicePlan, Verdict, MAX_PRICE, MAX_UNITS,
};
use pyo3::exceptions::{PyRuntimeError, PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyBool, PyInt, PyString, PyTuple};

fn invalid_kernel() -> PyErr {
    PyRuntimeError::new_err("invalid Rust core transition")
}

fn out_of_range() -> PyErr {
    PyValueError::new_err("integer outside permitted range")
}

// PyLong also accepts True and False. Match the protocol's exact type rule
// before converting or invoking any user-defined numeric conversions.
fn uint(value: &Bound<'_, PyAny>, maximum: u64) -> PyResult<u64> {
    if !value.is_exact_instance_of::<PyInt>() {
        return Err(out_of_range());
    }
    value
        .extract::<u64>()
        .ok()
        .filter(|v| *v <= maximum)
        .ok_or_else(out_of_range)
}

fn boolean(value: &Bound<'_, PyAny>) -> PyResult<bool> {
    if !value.is_exact_instance_of::<PyBool>() {
        return Err(PyValueError::new_err("expected local decisions"));
    }
    value.extract::<bool>()
}

#[pyfunction]
#[pyo3(signature=(credit, spent, price, *, original, repeated, verified))]
fn service_effect(
    credit: &Bound<'_, PyAny>,
    spent: &Bound<'_, PyAny>,
    price: &Bound<'_, PyAny>,
    original: &Bound<'_, PyAny>,
    repeated: &Bound<'_, PyAny>,
    verified: &Bound<'_, PyAny>,
) -> PyResult<(u8, u64)> {
    let result = service_plan(
        uint(credit, MAX_UNITS)?,
        uint(spent, MAX_UNITS)?,
        uint(price, MAX_PRICE)?,
        JournalFacts {
            original: boolean(original)?,
            repeated: boolean(repeated)?,
            verified: boolean(verified)?,
        },
    );
    match result {
        Ok(ServicePlan::Refuse { spent }) => Ok((0, spent)),
        Ok(ServicePlan::Replay { spent }) => Ok((1, spent)),
        Ok(ServicePlan::Charge { next_spent, .. }) => Ok((2, next_spent)),
        Err(ServiceError::OutOfRange) => Err(out_of_range()),
        Err(ServiceError::InvalidTransition) => Err(invalid_kernel()),
    }
}

#[pyclass(frozen, module = "popperpad._native")]
struct Gate(State);

#[pymethods]
impl Gate {
    #[new]
    fn new() -> Self {
        Self(State::default())
    }

    #[getter]
    fn stopped(&self) -> bool {
        self.0 == State::Stopped
    }

    #[getter]
    fn clear_polls(&self) -> u8 {
        match self.0 {
            State::Hold | State::Stopped => 0,
            State::FirstClear => 1,
            State::Ready => 2,
        }
    }

    #[getter]
    fn permitted(&self) -> bool {
        self.0.permitted()
    }

    #[pyo3(signature=(*,clear,live,control))]
    fn poll(
        &self,
        clear: &Bound<'_, PyAny>,
        live: &Bound<'_, PyAny>,
        control: &Bound<'_, PyAny>,
    ) -> PyResult<Self> {
        // The old gate used `is True`. Unknown sensors hold and invalid
        // generations stop, even for truthy objects or numeric 1.
        let mode = if control.is_exact_instance_of::<PyString>() {
            Control::from_local(&control.extract::<String>()?)
        } else {
            Control::Disabled
        };
        self.0
            .poll(mode, boolean(live).unwrap_or(false), boolean(clear).ok())
            .map(Self)
            .map_err(|_| invalid_kernel())
    }
}

fn intent_of(value: &str) -> PyResult<Intent> {
    match value {
        "prove" => Ok(Intent::Prove),
        "refute" => Ok(Intent::Refute),
        _ => Err(PyTypeError::new_err("intent must be RunIntent")),
    }
}

#[pyfunction]
fn recipe_applies(verdict_on_pass: &str, intent: &str) -> PyResult<bool> {
    Ok(intent_of(intent)?.applies(verdict_on_pass))
}

#[pyfunction]
fn aggregate(intent: &str, categories: &Bound<'_, PyTuple>) -> PyResult<&'static str> {
    let intent = intent_of(intent)?;
    let mut evidence = Evidence::default();
    for value in categories.iter() {
        let category = match value.extract::<&str>()? {
            "pass" => Verdict::Pass,
            "fail" => Verdict::Fail,
            "inconclusive" => Verdict::Inconclusive,
            _ => return Err(PyTypeError::new_err("invalid category")),
        };
        evidence = evidence.observe(category);
    }
    match evidence.decide(intent).map_err(|_| invalid_kernel())? {
        Verdict::Pass => Ok("PASS"),
        Verdict::Fail => Ok("FAIL"),
        Verdict::Inconclusive => Ok("INCONCLUSIVE"),
    }
}

#[pymodule]
mod _native {
    #[pymodule_export]
    use super::{aggregate, recipe_applies, service_effect, Gate};
}
