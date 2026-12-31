//! The library of theorems that every game can use, and how anybody can rebuild it.
//!
//! The file next to this one has the statements of set.mm, the main collection of the Metamath project, up to where the
//! private sections of its authors begin, without remarks and proofs. `examples/set_mm.rs` makes it: that program checks
//! every proof of set.mm with the checker of this folder, writes the statements down again, reads them back and compares.
//!
//! set.mm is in the public domain (CC0 1.0). It is the work of Norman Megill and many others.

use super::checker::{Apart, Checker, Scope, Step};
use super::reader::{Event, Reader, Style, Theorem};
use super::theory::{Label, Layer, Theory};
use popperpad_commons::value::bad;
use popperpad_core::Result;
use std::collections::BTreeMap;
use std::sync::OnceLock;

/// The library, as the settings of a game name it: the collection and the beginning of its commit.
pub const LIBRARY: &str = "set.mm@b8eaa8cb3509";
/// Where it comes from: `https://raw.githubusercontent.com/metamath/set.mm/COMMIT/set.mm`.
pub const COMMIT: &str = "b8eaa8cb3509c421bb558beedf4a7dbfa41c3622";
/// The SHA-256 of set.mm at that commit.
pub const SOURCE_SHA256: &str = "93f2fadd0757fd80a090055cb33fb9bb9846e1577536c0e26eb169afe757993d";
/// The SHA-256 of the data file.
pub const PACKED_SHA256: &str = "c40b73cd04312c545207d239471e815547635a064a379d9c7c73b1314137d117";
/// The data file.
pub static PACKED: &[u8] = include_bytes!("set.mm.statements");

/// The data file is a little under 5 MB when it is unpacked.
const MOST_UNPACKED: usize = 16 << 20;
/// How hard to look for a short packing. 10 is the most.
const SQUEEZE: u8 = 10;
/// Between the statements and the list of what they rest on.
const PARTING: &str = "$( Which axioms the theorems rest on $)\n";
/// The remark in set.mm where the private sections begin.
const END: &str = "$( Begin $[ set-mbox.mm $] $)";

/// What checking a whole collection found.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Report {
    /// Proofs that are right.
    pub proofs: usize,
    /// Axioms, definitions and rules of grammar.
    pub axioms: usize,
    /// Symbols copied and compared, for all proofs and for the hardest one.
    pub work: u64,
    pub hardest: (String, u64),
    /// The most symbols one proof wrote.
    pub written: usize,
}

/// Told about every rule: the theory with it, its name, and the steps of its proof if it has one.
type Each<'a> = dyn FnMut(&Theory, &str, Option<&[Step]>) + 'a;

/// Check every proof of a collection. Calls `each` with the name of a statement and the steps of its proof.
fn verify(text: &str, each: &mut Each) -> Result<Report> {
    let mut reader = Reader::new(Theory::default(), text, Style::Whole);
    let (mut checker, mut report) = (Checker::default(), Report::default());
    while let Some(event) = reader.next_event()? {
        match event {
            Event::Rule(label) => {
                report.axioms += 1;
                each(&reader.theory, reader.theory.label_name(label), None);
            }
            Event::Theorem(theorem) => {
                let before = checker.work;
                let steps = prove(&mut checker, &reader, &theorem)
                    .or_else(|error| reader.wrong(format!("{}: {error}", theorem.name)))?;
                let work = checker.work - before;
                if work > report.hardest.1 {
                    report.hardest = (theorem.name.to_owned(), work);
                }
                report.proofs += 1;
                reader.add(&theorem);
                each(&reader.theory, theorem.name, Some(&steps));
            }
        }
    }
    report.work = checker.work;
    report.written = checker.written;
    Ok(report)
}

fn prove(checker: &mut Checker, reader: &Reader, theorem: &Theorem) -> Result<Vec<Step>> {
    let scope = Scope {
        theory: &reader.theory,
        local: reader.local(),
        given: &theorem.labels,
    };
    let steps = scope.read(&theorem.statement, &theorem.proof)?;
    let mut pairs = reader.apart().to_vec();
    pairs.sort_unstable();
    let apart = Apart {
        pairs: &pairs,
        inner: false,
    };
    let most = checker.work + super::checker::MOST_WORK;
    checker.check(&reader.theory, &theorem.statement, apart, &steps, most)?;
    Ok(steps)
}

/// Collects [`Rests`] while the proofs are read.
#[derive(Default)]
struct Trace {
    axioms: Vec<String>,
    known: BTreeMap<Vec<u16>, u32>,
    sets: Vec<Vec<u16>>,
    /// The set of every statement, by its number in the theory. Nothing for variables and rules of grammar.
    of: Vec<Option<u32>>,
    /// The sets of the theorems, in their order.
    theorems: Vec<u32>,
}

impl Trace {
    fn set(&mut self, set: Vec<u16>) -> u32 {
        if let Some(number) = self.known.get(&set) {
            return *number;
        }
        let number = self.sets.len() as u32;
        self.sets.push(set.clone());
        self.known.insert(set, number);
        number
    }

    fn note(&mut self, theory: &Theory, name: &str, steps: Option<&[Step]>) {
        let Some(label) = theory.label(name) else {
            return;
        };
        let set = match steps {
            None if !is_axiom(theory, label) => return,
            None => {
                self.axioms.push(name.to_owned());
                self.set(vec![(self.axioms.len() - 1) as u16])
            }
            Some(steps) => {
                let mut below: Vec<u32> = steps
                    .iter()
                    .filter_map(|step| match step {
                        Step::Use(label) => self.of.get(*label as usize).copied().flatten(),
                        _ => None,
                    })
                    .collect();
                below.sort_unstable();
                below.dedup();
                let mut set: Vec<u16> = below
                    .iter()
                    .flat_map(|number| self.sets[*number as usize].iter().copied())
                    .collect();
                set.sort_unstable();
                set.dedup();
                let number = self.set(set);
                self.theorems.push(number);
                number
            }
        };
        self.of.resize(theory.labels() as usize, None);
        self.of[label as usize] = Some(set);
    }
}

/// A statement that is taken for true without proof. Definitions only say how something is written.
pub fn is_axiom(theory: &Theory, label: Label) -> bool {
    let shows = theory
        .frame(label)
        .and_then(|frame| frame.show().first().copied());
    shows.is_some_and(|symbol| theory.symbol_name(symbol) == "|-")
        && theory.frame(label).is_some_and(|frame| !frame.proved())
        && !theory.label_name(label).starts_with("df-")
}

/// Only the statements of a collection: no remarks, no proofs, one statement on a line.
fn statements(text: &str) -> String {
    let (mut out, mut remark, mut proof) = (String::new(), false, false);
    for token in text.split_ascii_whitespace() {
        match token {
            "$(" => remark = true,
            "$)" => remark = false,
            _ if remark => {}
            "$=" => proof = true,
            "$." | "${" | "$}" => {
                proof = false;
                out.push_str(token);
                out.push('\n');
            }
            _ if proof => {}
            _ => {
                out.push_str(token);
                out.push(' ');
            }
        }
    }
    out
}

/// The second part of the data file: the axioms, the sets of them that occur, and the set of every theorem.
fn write_rests(trace: &Trace, theorems: usize) -> String {
    let theorems = &trace.theorems[..theorems];
    let sets = theorems
        .iter()
        .map(|set| *set as usize + 1)
        .max()
        .unwrap_or(0);
    let axioms = trace.sets[..sets].iter().flatten().max();
    let axioms = axioms.map_or(0, |axiom| usize::from(*axiom) + 1);
    let line = |numbers: &mut dyn Iterator<Item = u32>| {
        let words: Vec<String> = numbers.map(|number| number.to_string()).collect();
        words.join(" ") + "\n"
    };
    let mut out = trace.axioms[..axioms].join(" ") + "\n";
    out += &line(&mut theorems.iter().copied());
    for set in &trace.sets[..sets] {
        out += &line(&mut set.iter().map(|axiom| u32::from(*axiom)));
    }
    out
}

/// Which axioms every theorem of the library rests on in the end.
#[derive(Debug, Default)]
pub struct Rests {
    axioms: Vec<String>,
    sets: Vec<Vec<usize>>,
    /// The set of every theorem, by the number of its label.
    of: BTreeMap<Label, usize>,
}

impl Rests {
    fn read(text: &str, layer: &Layer) -> Option<Self> {
        let mut lines = text.lines();
        let axioms: Vec<String> = lines.next()?.split(' ').map(str::to_owned).collect();
        let numbers = |line: &str| -> Option<Vec<usize>> {
            // A line can be empty: a few theorems need no axiom at all.
            line.split_ascii_whitespace()
                .map(|word| word.parse().ok())
                .collect()
        };
        let of = numbers(lines.next()?)?;
        let sets: Vec<Vec<usize>> = lines.map(numbers).collect::<Option<_>>()?;
        let theory = Theory::on(layer);
        let proved = theory
            .rules()
            .filter(|label| theory.frame(*label).is_some_and(|frame| frame.proved()));
        let of = proved.zip(of).collect();
        Some(Self { axioms, sets, of })
    }

    /// The names of the axioms that a theorem of the library rests on.
    pub fn below(&self, theorem: Label) -> impl Iterator<Item = &str> {
        let set = self.of.get(&theorem).and_then(|set| self.sets.get(*set));
        let axioms = set.into_iter().flatten();
        axioms.filter_map(|axiom| self.axioms.get(*axiom).map(String::as_str))
    }
}

/// The data file, unpacked and cut into its two parts.
fn unpack(packed: &[u8]) -> Result<(String, String)> {
    let raw = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(packed, MOST_UNPACKED);
    let text = raw.ok().and_then(|raw| String::from_utf8(raw).ok());
    let parts = text.as_deref().and_then(|text| text.split_once(PARTING));
    match parts {
        Some((statements, rests)) => Ok((statements.to_owned(), rests.to_owned())),
        None => bad("this is no packed library"),
    }
}

/// Read a collection without looking at its proofs.
fn read(text: &str, style: Style) -> Result<Layer> {
    let mut reader = Reader::new(Theory::default(), text, style);
    while let Some(event) = reader.next_event()? {
        if let Event::Theorem(theorem) = event {
            reader.add(&theorem);
        }
    }
    Ok(reader.theory.into_layer())
}

/// The library, read when it is first needed. That takes a few hundredths of a second, and it stays in memory.
pub fn layer() -> &'static Layer {
    static LAYER: OnceLock<Layer> = OnceLock::new();
    LAYER.get_or_init(|| {
        let (statements, _) = unpack(PACKED).expect("a test unpacks the library");
        read(&statements, Style::Statements).expect("a test reads the library")
    })
}

/// Which axioms the theorems rest on, read when it is first needed.
pub fn rests() -> &'static Rests {
    static RESTS: OnceLock<Rests> = OnceLock::new();
    RESTS.get_or_init(|| {
        let (_, rests) = unpack(PACKED).expect("a test unpacks the library");
        Rests::read(&rests, layer()).expect("a test reads the library")
    })
}

/// What [`build`] makes of a collection.
#[derive(Debug)]
pub struct Built {
    pub report: Report,
    /// The data file.
    pub packed: Vec<u8>,
    /// Bytes of the data file when it is unpacked.
    pub unpacked: usize,
    /// Theorems, and all axioms, definitions and rules of grammar, in the data file.
    pub theorems: usize,
    pub others: usize,
    /// Bytes the statements take in memory, about.
    pub memory: usize,
}

/// Check every proof of a collection and make the data file from it. The statements are read back from the file and
/// have to be exactly those of the collection.
pub fn build(source: &str) -> Result<Built> {
    let Some(end) = source.find(END) else {
        return bad("this collection does not say where its private sections begin");
    };
    let mut trace = Trace::default();
    let report = verify(source, &mut |theory, name, steps| {
        trace.note(theory, name, steps)
    })?;
    let main = read(&source[..end], Style::Whole)?;
    let theory = Theory::on(&main);
    let theorems = theory
        .rules()
        .filter(|label| theory.frame(*label).is_some_and(|frame| frame.proved()))
        .count();
    let text = statements(&source[..end]) + PARTING + &write_rests(&trace, theorems);
    let packed = miniz_oxide::deflate::compress_to_vec_zlib(text.as_bytes(), SQUEEZE);
    let (statements, rests) = unpack(&packed)?;
    if read(&statements, Style::Statements)? != main {
        return bad("the data file does not say the same as the collection");
    }
    if Rests::read(&rests, &main).is_none() {
        return bad("the list of axioms in the data file cannot be read back");
    }
    Ok(Built {
        report,
        packed,
        unpacked: text.len(),
        theorems,
        others: main.rules() - theorems,
        memory: main.size(),
    })
}
