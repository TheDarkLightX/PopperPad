//! Best known values, as public facts with where they were read. Nothing here is computed or guessed: each row says
//! what its source says, on the day it was read. Newer results may exist.

/// What is known about one case.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Known {
    /// The best value, and proved to be the best.
    Proved(u64),
    /// The best value anybody has published, with the best bound on the other side if the source gives one.
    Best { value: u64, bound: Option<u64> },
    /// The source says nobody knows.
    Open,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Record {
    /// The family the case belongs to.
    pub family: &'static str,
    /// The case in words, like "10 marks".
    pub case: &'static str,
    pub known: Known,
    /// What is counted, like "length" or "multiplications".
    pub counts: &'static str,
    pub source: &'static str,
    /// The day the source was read, as YYYY-MM-DD.
    pub read: &'static str,
}

const DAY: &str = "2026-12-28";
const OEIS_GOLOMB: &str = "https://oeis.org/A003022";
const LABS: &str = "https://arxiv.org/abs/1512.02475";
const LABS_2025: &str = "https://arxiv.org/abs/2504.00987";
const FMM: &str = "https://fmm.univ-lille.fr/";
const F2_RANK: &str = "https://arxiv.org/abs/2610.11823";
const CAN: &str = "https://arxiv.org/abs/2510.17596";
const CAN_2: &str = "https://arxiv.org/abs/1901.03594";
const NIST: &str = "https://math.nist.gov/coveringarrays/ipof/";
const COLBOURN_23: &str = "https://www.data2intelligence.de/ColbournTables/t2v3.html";
const COLBOURN_32: &str = "https://www.data2intelligence.de/ColbournTables/t3v2.html";
const COLBOURN_33: &str = "https://www.data2intelligence.de/ColbournTables/t3v3.html";
const BROUWER: &str = "https://aeb.win.tue.nl/codes/Andw.html";
const STRAUS: &str = "https://arxiv.org/abs/2509.00128";
const ETP: &str = "https://teorth.github.io/equational_theories/blueprint/677-chapter.html";
const QUEENS: &str = "https://oeis.org/A088202";
const SORTING: &str = "https://bertdobbelaere.github.io/sorting_networks.html";

macro_rules! rows {
    ($family:expr, $counts:expr, $source:expr, [$(($case:expr, $known:expr)),* $(,)?]) => {
        [$(Record { family: $family, case: $case, known: $known, counts: $counts, source: $source, read: DAY }),*]
    };
}

const fn best(value: u64) -> Known {
    Known::Best { value, bound: None }
}

const GOLOMB: [Record; 27] = rows!(
    "golomb",
    "length",
    OEIS_GOLOMB,
    [
        ("2 marks", Known::Proved(1)),
        ("3 marks", Known::Proved(3)),
        ("4 marks", Known::Proved(6)),
        ("5 marks", Known::Proved(11)),
        ("6 marks", Known::Proved(17)),
        ("7 marks", Known::Proved(25)),
        ("8 marks", Known::Proved(34)),
        ("9 marks", Known::Proved(44)),
        ("10 marks", Known::Proved(55)),
        ("11 marks", Known::Proved(72)),
        ("12 marks", Known::Proved(85)),
        ("13 marks", Known::Proved(106)),
        ("14 marks", Known::Proved(127)),
        ("15 marks", Known::Proved(151)),
        ("16 marks", Known::Proved(177)),
        ("17 marks", Known::Proved(199)),
        ("18 marks", Known::Proved(216)),
        ("19 marks", Known::Proved(246)),
        ("20 marks", Known::Proved(283)),
        ("21 marks", Known::Proved(333)),
        ("22 marks", Known::Proved(356)),
        ("23 marks", Known::Proved(372)),
        ("24 marks", Known::Proved(425)),
        ("25 marks", Known::Proved(480)),
        ("26 marks", Known::Proved(492)),
        ("27 marks", Known::Proved(553)),
        ("28 marks", Known::Proved(585)),
    ]
);

/// Tables 1 and 2 are proved by exhaustive search. Table 3 gives the best rows with a mirror symmetry found up to 2016.
/// For several lengths better rows without that symmetry were found in 2025, see [`LABS_NEW`].
const LABS_ROWS: [Record; 10] = rows!(
    "labs",
    "energy",
    LABS,
    [
        ("length 13", Known::Proved(6)),
        ("length 33", Known::Proved(64)),
        ("length 64", Known::Proved(208)),
        ("length 66", Known::Proved(257)),
        ("length 67", best(241)),
        ("length 71", best(275)),
        ("length 77", best(358)),
        ("length 83", best(377)),
        ("length 91", best(477)),
        ("length 101", best(578)),
    ]
);

/// Table II of Zhang, Shen, Kumar and Pistoia (2025): new best rows from a search on graphics processors.
const LABS_NEW: [Record; 10] = rows!(
    "labs",
    "energy",
    LABS_2025,
    [
        ("length 92", best(490)),
        ("length 98", best(529)),
        ("length 99", best(553)),
        ("length 104", best(600)),
        ("length 106", best(645)),
        ("length 107", best(645)),
        ("length 109", best(658)),
        ("length 113", best(736)),
        ("length 119", best(787)),
        ("length 120", best(824)),
    ]
);

/// The catalogue lists the best known rank of each size. Some of its ways use fractions, which a check over the
/// integers does not accept. 2 by 2 by 2 is proved: Winograd, 1971.
const FMM_ROWS: [Record; 14] = rows!(
    "matmul",
    "multiplications",
    FMM,
    [
        ("2×2 by 2×2", Known::Proved(7)),
        ("2×3 by 3×3", best(15)),
        ("2×3 by 3×4", best(20)),
        (
            "3×3 by 3×3, with fractions",
            Known::Best {
                value: 23,
                bound: Some(19)
            }
        ),
        ("3×3 by 3×4", best(29)),
        ("3×3 by 3×5", best(36)),
        ("3×4 by 4×4", best(38)),
        ("3×4 by 4×5", best(47)),
        ("2×4 by 4×5", best(32)),
        ("2×5 by 5×5", best(40)),
        ("4×4 by 4×4", best(48)),
        ("4×4 by 4×5", best(61)),
        ("4×5 by 5×5", best(76)),
        ("5×5 by 5×5", best(93)),
    ]
);

/// Laderman's 23 is the fewest mod 2, and so with whole numbers too: an integer way read mod 2 keeps its products.
const F2_ROWS: [Record; 1] = rows!(
    "matmul",
    "multiplications",
    F2_RANK,
    [("3×3 by 3×3, mod 2 or with whole numbers", Known::Proved(23)),]
);

const CAN_ROWS: [Record; 5] = rows!(
    "covering-array",
    "tests",
    CAN,
    [
        ("3 of 17 switches", Known::Proved(18)),
        ("3 of 18 switches", Known::Proved(18)),
        ("3 of 19 switches", Known::Proved(18)),
        ("3 of 20 switches", Known::Proved(18)),
        ("4 of 18 switches", Known::Proved(36)),
    ]
);

/// A computer search showed that no list of 14 serves 11 settings, and a list of 15 for 20 settings is known.
const CAN_2_ROWS: [Record; 3] = rows!(
    "covering-array",
    "tests",
    CAN_2,
    [
        ("2 of 10 settings with 3 positions", Known::Proved(14)),
        ("2 of 11 settings with 3 positions", Known::Proved(15)),
        ("2 of 20 settings with 3 positions", Known::Proved(15)),
    ]
);

/// The lists that the United States standards institute offers as files, made by its IPOG-F program. Shorter lists
/// are known for most of these.
const NIST_ROWS: [Record; 6] = rows!(
    "covering-array",
    "tests in the file",
    NIST,
    [
        ("2 of 10 settings with 3 positions", best(19)),
        ("2 of 20 settings with 3 positions", best(21)),
        ("2 of 10 settings with 4 positions", best(29)),
        ("3 of 10 settings with 3 positions", best(66)),
        ("3 of 12 switches", best(19)),
        ("3 of 20 switches", best(25)),
    ]
);

/// Charles Colbourn's tables of the shortest lists known, as they stood in November 2024, kept by Ulrike Grömping.
const COLBOURN: [Record; 7] = [
    rows!(
        "covering-array",
        "tests",
        COLBOURN_23,
        [("2 of 29 settings with 3 positions", best(17))]
    )[0],
    rows!(
        "covering-array",
        "tests",
        COLBOURN_32,
        [("3 of 12 switches", best(15))]
    )[0],
    rows!(
        "covering-array",
        "tests",
        COLBOURN_32,
        [("3 of 16 switches", best(17))]
    )[0],
    rows!(
        "covering-array",
        "tests",
        COLBOURN_32,
        [("3 of 23 switches", best(20))]
    )[0],
    rows!(
        "covering-array",
        "tests",
        COLBOURN_33,
        [("3 of 6 settings with 3 positions", best(33))]
    )[0],
    rows!(
        "covering-array",
        "tests",
        COLBOURN_33,
        [("3 of 8 settings with 3 positions", best(42))]
    )[0],
    rows!(
        "covering-array",
        "tests",
        COLBOURN_33,
        [("3 of 14 settings with 3 positions", best(45))]
    )[0],
];

const CODES: [Record; 8] = rows!(
    "constant-weight-code",
    "words",
    BROUWER,
    [
        ("length 6, distance 4, weight 3", Known::Proved(4)),
        ("length 7, distance 4, weight 3", Known::Proved(7)),
        ("length 8, distance 4, weight 3", Known::Proved(8)),
        ("length 9, distance 4, weight 3", Known::Proved(12)),
        ("length 10, distance 4, weight 3", Known::Proved(13)),
        ("length 11, distance 4, weight 3", Known::Proved(17)),
        ("length 12, distance 4, weight 3", Known::Proved(20)),
        (
            "length 18, distance 6, weight 5",
            Known::Best {
                value: 69,
                bound: Some(72)
            }
        ),
    ]
);

const QUEEN_ROWS: [Record; 5] = rows!(
    "colouring",
    "colours",
    QUEENS,
    [
        ("8 by 8 queen board", Known::Proved(9)),
        ("10 by 10 queen board", Known::Proved(11)),
        ("12 by 12 queen board", Known::Proved(12)),
        ("26 by 26 queen board", Known::Proved(26)),
        ("27 by 27 queen board", Known::Open),
    ]
);

/// Proved up to 12 wires, the best known above. For 13 and 16, a proof that 45 and 60 are the fewest was reported in
/// 2026. The list read here does not show it yet.
const SORTING_ROWS: [Record; 6] = rows!(
    "sorting-network",
    "comparators",
    SORTING,
    [
        ("8 wires", Known::Proved(19)),
        ("10 wires", Known::Proved(29)),
        ("12 wires", Known::Proved(39)),
        (
            "13 wires",
            Known::Best {
                value: 45,
                bound: Some(43)
            }
        ),
        (
            "15 wires",
            Known::Best {
                value: 56,
                bound: Some(51)
            }
        ),
        (
            "16 wires",
            Known::Best {
                value: 60,
                bound: Some(55)
            }
        ),
    ]
);

const OPEN: [Record; 2] = [
    Record {
        family: "erdos-straus",
        case: "every n up to 10^18 has three fractions",
        known: Known::Proved(1_000_000_000_000_000_000),
        counts: "largest number checked",
        source: STRAUS,
        read: DAY,
    },
    Record {
        family: "magma",
        case: "law 677 does not force law 255 on finite sets, settled in December 2026",
        known: Known::Best {
            value: 377,
            bound: None,
        },
        counts: "elements of the table that shows it",
        source: ETP,
        read: DAY,
    },
];

/// Every record, family by family.
pub fn all() -> impl Iterator<Item = &'static Record> {
    GOLOMB
        .iter()
        .chain(&LABS_ROWS)
        .chain(&LABS_NEW)
        .chain(&FMM_ROWS)
        .chain(&F2_ROWS)
        .chain(&CAN_ROWS)
        .chain(&CAN_2_ROWS)
        .chain(&NIST_ROWS)
        .chain(&COLBOURN)
        .chain(&CODES)
        .chain(&QUEEN_ROWS)
        .chain(&SORTING_ROWS)
        .chain(&OPEN)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_records_agree_with_what_the_families_know() {
        for (record, marks) in GOLOMB.iter().zip(2..) {
            assert_eq!(
                record.known,
                Known::Proved(u64::from(crate::golomb::SHORTEST[marks - 1]))
            );
        }
        for record in LABS_ROWS
            .iter()
            .filter(|r| matches!(r.known, Known::Proved(_)))
        {
            let length: usize = record.case.trim_start_matches("length ").parse().unwrap();
            assert_eq!(
                record.known,
                Known::Proved(u64::from(crate::labs::LOWEST[length - 3]))
            );
        }
        for record in QUEEN_ROWS
            .iter()
            .filter(|r| matches!(r.known, Known::Proved(_)))
        {
            let n: usize = record.case.split(' ').next().unwrap().parse().unwrap();
            assert_eq!(
                record.known,
                Known::Proved(u64::from(crate::colouring::QUEENS[n - 1]))
            );
        }
        for record in SORTING_ROWS
            .iter()
            .filter(|r| matches!(r.known, Known::Proved(_)))
        {
            let n: usize = record.case.split(' ').next().unwrap().parse().unwrap();
            assert_eq!(
                record.known,
                Known::Proved(u64::from(crate::sorting::FEWEST[n - 2]))
            );
        }
        for record in all() {
            assert!(crate::get(record.family).is_some(), "{}", record.family);
            assert!(record.source.starts_with("https://"));
        }
    }
}
