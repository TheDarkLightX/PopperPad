//! What the rules of the commons promise, as games small enough to look at every way they can go.
//!
//! Each file says in a few lines what one person can count on and lets everybody else do their worst. The solver in
//! [`arena`] answers each question, ZenoFCIS answers it again with a certificate, and the tests in `tests/` act the
//! games out with signed lines and compare what the real rules make of them.

pub mod arena;
pub mod circle;
pub mod designs;
pub mod draw;
pub mod host;
pub mod keep;
pub mod outside;
pub mod sealed;
pub mod swap;
pub mod verdict;
pub mod work;

/// Every question, in the order of the page that explains them.
#[must_use]
pub fn cases() -> Vec<arena::Case> {
    [
        sealed::cases(),
        draw::cases(),
        work::cases(),
        host::cases(),
        swap::cases(),
        circle::cases(),
        keep::cases(),
    ]
    .concat()
}
