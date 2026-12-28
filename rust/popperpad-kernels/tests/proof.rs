//! Proof games: right proofs pass, and every way to cheat is refused.

// The time bound of a check is measured here, outside the pure library.
#![allow(clippy::disallowed_types)]

use popperpad_commons::terms::Play;
use popperpad_core::{object, Json};
use popperpad_kernels::proof::library::{PACKED, PACKED_SHA256};
use popperpad_kernels::proof::{from_mm, lookup, to_mm, LIBRARY};
use popperpad_kernels::{get, write_answer, Family};
use sha2::{Digest, Sha256};
use std::time::Instant;

fn family() -> &'static dyn Family {
    get("proof").unwrap()
}

fn goal(name: &str, given: &[&str], show: &str, apart: &[(&str, &str)]) -> Json {
    let apart: Vec<Json> = apart
        .iter()
        .map(|(a, b)| Json::Array(vec![Json::from(*a), Json::from(*b)]))
        .collect();
    let given: Vec<Json> = given.iter().map(|one| Json::from(*one)).collect();
    object! {"name" => name, "given" => given, "show" => show, "apart" => apart}
}

fn game(upto: &str, more: &str, goals: Vec<Json>, beat: u64) -> Json {
    object! {"library" => LIBRARY, "upto" => upto, "more" => more, "goals" => goals, "beat" => beat}
}

fn answer(proofs: &[(u64, &str)]) -> Json {
    with_lemmas(vec![], proofs)
}

fn with_lemmas(lemmas: Vec<Json>, proofs: &[(u64, &str)]) -> Json {
    let proofs: Vec<Json> = proofs
        .iter()
        .map(|(goal, proof)| Json::Array(vec![Json::from(*goal), Json::from(*proof)]))
        .collect();
    object! {"lemmas" => lemmas, "proofs" => proofs}
}

fn lemma(name: &str, given: &[&str], show: &str, proof: &str) -> Json {
    let Json::Object(mut lemma) = goal(name, given, show, &[]) else {
        unreachable!()
    };
    lemma.insert("proof".into(), Json::from(proof));
    Json::Object(lemma)
}

fn check(params: &Json, answer: &Json) -> Result<u64, String> {
    let checked = family().check(params, None, answer, None);
    checked.map_err(|error| error.to_string())
}

fn refused(params: &Json, answer: &Json, why: &str) {
    let error = check(params, answer).expect_err(why);
    assert!(error.contains(why), "{error}");
}

fn not_admitted(params: &Json, why: &str) {
    let error = family().admit(params).expect_err(why).to_string();
    assert!(error.contains(why), "{error}");
}

/// From ph and ( ph -> ps ), ps, twice in a row: a small rule that the library has soon after the axioms, so it is hidden
/// from there on.
fn chain() -> Json {
    let given = ["|- ( ps -> ch )", "|- ph", "|- ( ph -> ps )"];
    game("ax-3", "", vec![goal("chain", &given, "|- ch", &[])], 0)
}

#[test]
fn the_data_file_is_the_one_that_was_made() {
    let hash = Sha256::digest(PACKED);
    let hash: String = hash.iter().map(|byte| format!("{byte:02x}")).collect();
    assert_eq!(hash, PACKED_SHA256);
    assert!(PACKED.len() < 1_500_000);
}

#[test]
fn a_right_proof_counts_and_text_becomes_an_answer() {
    let params = chain();
    // The variables are A to C, what is given is D to F, and ax-mp is G.
    let right = answer(&[(0, "( ax-mp ) BCABEFGDG")]);
    assert_eq!(check(&params, &right), Ok(1));
    let long = "${ chain.1 $e |- ( ps -> ch ) $. chain.2 $e |- ph $. chain.3 $e |- ( ph -> ps ) $.
                chain $p |- ch $= wps wch wph wps chain.2 chain.3 ax-mp chain.1 ax-mp $. $}";
    assert_eq!(from_mm(&params, None, long).unwrap(), right);
    let short = long.replace(
        "wps wch wph wps chain.2 chain.3 ax-mp chain.1 ax-mp",
        "( ax-mp ) BCABE FGDG",
    );
    assert_eq!(from_mm(&params, None, &short).unwrap(), right);
    let picture = family().picture(&params, None, &right).unwrap();
    let text = picture.get("text").and_then(Json::as_str).unwrap();
    assert!(text.contains("axioms of the library: ax-mp."), "{text}");
}

#[test]
fn text_with_the_goals_can_be_filled_in() {
    let params = chain();
    let text = to_mm(&params, None).unwrap();
    assert!(text.contains("chain $p |- ch $= ? $."), "{text}");
    let error = from_mm(&params, None, &text).unwrap_err().to_string();
    assert!(error.contains("proves no goal"), "{error}");
    let lemma = "${ step.1 $e |- ph $. step.2 $e |- ( ph -> ps ) $.
                 step $p |- ps $= wph wps step.1 step.2 ax-mp $. $}\n${";
    let done = text
        .replacen("${", lemma, 1)
        .replace('?', "wps wch wph wps chain.2 chain.3 step chain.1 step");
    let answer = from_mm(&params, None, &done).unwrap();
    assert_eq!(check(&params, &answer), Ok(1));
    assert_eq!(
        answer.get("lemmas").and_then(Json::as_array).unwrap().len(),
        1
    );
}

#[test]
fn a_wrong_step_is_explained() {
    let text = "${ chain.1 $e |- ( ps -> ch ) $. chain.2 $e |- ph $. chain.3 $e |- ( ph -> ps ) $.
                chain $p |- ch $= wph wps chain.2 chain.1 ax-mp $. $}";
    let error = from_mm(&chain(), None, text).unwrap_err().to_string();
    for part in [
        "line 2",
        "step 5, ax-mp",
        "it needs \"|- ( ph -> ps )\"",
        "the stack has \"|- ( ps -> ch )\"",
        "Top of the stack: 1. \"wff ph\"",
    ] {
        assert!(error.contains(part), "{part} in {error}");
    }
}

#[test]
fn proofs_that_do_not_prove_are_refused() {
    let params = chain();
    for (proof, why) in [
        ("( ax-mp ) BCABEFG", "3 things are left on the stack"),
        ("( ax-mp ) ABEFG", "and it should show \"|- ch\""),
        ("( ax-mp ) BCABEFGDGE", "2 things are left on the stack"),
        (
            "( ax-mp ) G",
            "it needs 4 things on the stack, and there are only 0",
        ),
        ("( ax-mp ) EDABEFGDG", "a wff is expected for ph"),
        (
            "( ax-mq ) BCABEFGDG",
            "nothing before this proof is called ax-mq",
        ),
        (
            "( chain ) BCABEFGDG",
            "nothing before this proof is called chain",
        ),
        ("( ax-mp ) BCABEFGDH", "has the number 7"),
        ("( ax-mp ) BCABEFGDGU", "end inside a number"),
        ("( ax-mp ) BCABEFUZGDG", "a Z inside a number"),
        ("( ax-mp ) ZBCABEFGDG", "nothing to remember"),
        ("( ax-mp ) bcabefgdg", "the letters A to Z"),
        ("( ax-mp ) ?", "not finished"),
        ("( ax-mp ) BCABEFGD?", "not finished"),
        ("( ax-mp ) UUUUUUUUUUUUUUUUUUUUUUUUUUUA", "far too large"),
        ("( ax-mp ) ", "the proof is empty"),
        ("( ax-mp ) BCABEFGDG ", "with single spaces"),
        (
            "( ax-mp  ) BCABEFGDG",
            "nothing before this proof is called",
        ),
        ("ax-mp", "is written as"),
        ("( wph ax-mp ) BCABEFHDH", "has its number already"),
        ("( min ax-mp ) BCABEFHDH", "belongs to another statement"),
    ] {
        refused(&params, &answer(&[(0, proof)]), why);
    }
}

#[test]
fn nothing_is_used_before_it_is_proved() {
    let params = chain();
    // A lemma that uses itself, a later one, or the goal.
    let around = |name: &str| format!("( {name} ) ABCDEFG");
    let given = ["|- ( ps -> ch )", "|- ph", "|- ( ph -> ps )"];
    for used in ["one", "two", "chain"] {
        let lemmas = vec![
            lemma("one", &given, "|- ch", &around(used)),
            lemma("two", &given, "|- ch", &around("one")),
        ];
        let why = format!("nothing before this proof is called {used}");
        refused(&params, &with_lemmas(lemmas, &[(0, &around("two"))]), &why);
    }
    let lemmas = vec![
        lemma("one", &given, "|- ch", "( ax-mp ) BCABEFGDG"),
        lemma("two", &given, "|- ch", &around("one")),
    ];
    assert_eq!(
        check(&params, &with_lemmas(lemmas, &[(0, &around("two"))])),
        Ok(1)
    );
}

#[test]
fn names_are_new_and_plain() {
    let params = chain();
    let given = ["|- ph"];
    let long = "x".repeat(65);
    for (name, why) in [
        ("syl", "in use already"),
        ("wph", "in use already"),
        ("chain", "in use already"),
        ("wff", "in use already"),
        ("a b", "a name has letters"),
        ("a$", "a name has letters"),
        (&long, "too long"),
        ("", "missing"),
    ] {
        let lemmas = vec![lemma(name, &given, "|- ph", "( ) B")];
        refused(
            &params,
            &with_lemmas(lemmas, &[(0, "( ax-mp ) BCABEFGDG")]),
            why,
        );
    }
    let twice = vec![lemma("one", &given, "|- ph", "( ) B"); 2];
    refused(
        &params,
        &with_lemmas(twice, &[(0, "( ax-mp ) BCABEFGDG")]),
        "in use already",
    );
}

#[test]
fn variables_have_to_stay_apart() {
    // ax-5 needs x to stay out of ph.
    let show = "|- ( ( x = y -> z = w ) -> A. t ( x = y -> z = w ) )";
    let all = [("t", "x"), ("t", "y"), ("t", "z"), ("t", "w")];
    let proof = "( cv wceq wi ax-5 ) AFBFGCFDFGHEI";
    let params = |apart: &[(&str, &str)]| game("", "", vec![goal("still", &[], show, apart)], 0);
    let names = lookup(None, "ax-5", 1).unwrap()[0].needs.clone();
    assert_eq!(names, ["wph", "vx"]);
    assert_eq!(check(&params(&all), &answer(&[(0, proof)])), Ok(1));
    for left_out in 0..4 {
        let mut some = all.to_vec();
        some.remove(left_out);
        refused(&params(&some), &answer(&[(0, proof)]), "have to be apart");
    }
    // The same variable on both sides is never right, whatever the settings say.
    let same = game(
        "",
        "",
        vec![goal(
            "moves",
            &[],
            "|- ( x = y -> A. x x = y )",
            &[("x", "y")],
        )],
        0,
    );
    refused(
        &same,
        &answer(&[(0, "( cv wceq ax-5 ) ACBCDAE")]),
        "may share no variable",
    );
}

#[test]
fn hidden_statements_cannot_be_used() {
    let show = "|- ( ph -> ( ps -> ( ch -> ( ps -> ph ) ) ) )";
    let hidden = |upto| game(upto, "", vec![goal("deep", &[], show, &[])], 0);
    // From ax-1 and a1d twice, in the long way of writing.
    let text = "deep $p |- ( ph -> ( ps -> ( ch -> ( ps -> ph ) ) ) ) $=
                wph wch wps wph wi wi wps wph wps wph wi wch wph wps ax-1 a1d a1d $.";
    let answer = from_mm(&hidden(""), None, text).unwrap();
    assert_eq!(check(&hidden(""), &answer), Ok(1));
    assert_eq!(check(&hidden("a1d"), &answer), Ok(1));
    refused(
        &hidden("a1i"),
        &answer,
        "a1d is in the part of the library that this problem hides",
    );
    not_admitted(&hidden("no-such"), "no axiom or theorem called no-such");
    // Symbols that come later are hidden too.
    let later = game("a1i", "", vec![goal("deep", &[], "|- A = A", &[])], 0);
    not_admitted(
        &later,
        "belongs to the part of the library that this problem hides",
    );
    // A name of the hidden part cannot be given to something else.
    let lemmas = vec![lemma("a1d", &["|- ph"], "|- ph", "( ) B")];
    refused(
        &hidden("a1i"),
        &with_lemmas(lemmas, &[(0, "( ) A")]),
        "in use already",
    );
}

#[test]
fn growth_without_bound_is_refused_quickly() {
    // Every step doubles the formula: ( X -> X ) from X, then its proof by id.
    let params = game(
        "",
        "",
        vec![goal("big", &[], "|- ( ( ph -> ps ) -> ( ch -> th ) )", &[])],
        0,
    );
    let doubling = |count: usize| {
        // wph, remember it, then "last, last, wi" again and again. Remembered steps are numbered from 6.
        let mut letters = "AZ".to_owned();
        for i in 0..count {
            let last = number(4 + 2 + i as u32);
            letters += &format!("{last}{last}EZ");
        }
        letters
    };
    let begun = Instant::now();
    for count in [30, 100, 5_000] {
        refused(
            &params,
            &answer(&[(0, &format!("( wi id ) {}", doubling(count)))]),
            "too large to check",
        );
    }
    // Many large steps that each stay below the bound for one.
    let mut wide = doubling(18);
    wide += &format!("{0}F", number(4 + 2 + 18)).repeat(5_000);
    refused(
        &params,
        &answer(&[(0, &format!("( wi id ) {wide}"))]),
        "too large to check",
    );
    println!("four hostile answers took {:?}", begun.elapsed());
    assert!(begun.elapsed().as_secs() < 8);
}

/// The letters for a number, by counting up to it.
fn number(wanted: u32) -> String {
    if wanted < 20 {
        return char::from(b'A' + wanted as u8).to_string();
    }
    let (mut rest, mut front) = (wanted / 20, String::new());
    while rest > 0 {
        front.insert(0, char::from(b'U' + ((rest - 1) % 5) as u8));
        rest = (rest - 1) / 5;
    }
    front + &number(wanted % 20)
}

#[test]
fn numbers_around_the_borders_mean_what_metamath_says() {
    for (at, letters) in [
        (0, "A"),
        (19, "T"),
        (20, "UA"),
        (39, "UT"),
        (40, "VA"),
        (119, "YT"),
        (120, "UUA"),
        (139, "UUT"),
        (140, "UVA"),
        (619, "YYT"),
        (620, "UUUA"),
    ] {
        assert_eq!(number(at), letters);
    }
    // 3 variables, 3 given and 1 name have the numbers 0 to 6. Remembered steps go on from 7.
    let params = chain();
    let many = |wanted: u32| format!("( ax-mp ) BCABE{}{}", "Z".repeat(700), number(wanted));
    for wanted in [7, 19, 20, 21, 119, 120, 121, 139, 140, 619, 620, 621, 706] {
        let left = "6 things are left on the stack at the end, and there should be one: 3. \"wff ph\"; 4. \"wff ps\"; \
                    5. \"|- ph\"; 6. \"|- ph\"";
        refused(&params, &answer(&[(0, &many(wanted))]), left);
    }
    let beyond = format!("( ax-mp ) BCABE{}{}", "Z".repeat(700), number(707));
    refused(&params, &answer(&[(0, &beyond)]), "has the number 707");
}

#[test]
fn the_host_can_add_axioms_and_people_see_it() {
    let more = "$c Wet $. wwet $a wff Wet $. rain $a |- ( ph -> Wet ) $.";
    let params = game("", more, vec![goal("soaked", &["|- ph"], "|- Wet", &[])], 0);
    let text = to_mm(&params, None).unwrap();
    assert!(text.contains("The host takes this for granted"));
    let done = text.replace('?', "wph wwet soaked.1 wph rain ax-mp");
    let found = from_mm(&params, None, &done).unwrap();
    assert_eq!(check(&params, &found), Ok(1));
    let picture = family().picture(&params, None, &found).unwrap();
    let text = picture.get("text").and_then(Json::as_str).unwrap();
    assert!(text.contains("what the host added: rain."), "{text}");
    assert!(family()
        .describe(&params, None)
        .contains("axioms of their own"));
    let error = from_mm(&params, None, &(done + " cheat $a |- Wet $.")).unwrap_err();
    assert!(error.to_string().contains("cannot add axioms"), "{error}");
}

#[test]
fn settings_that_make_no_sense_are_refused() {
    let one = |given: &[&str], show: &str, apart: &[(&str, &str)]| {
        game("", "", vec![goal("odd", given, show, apart)], 0)
    };
    not_admitted(&one(&[], "|- ( ph -> )", &[]), "stops making sense");
    not_admitted(&one(&[], "|- ( ph -> ps", &[]), "at its end");
    not_admitted(&one(&["|- -> ph"], "|- ps", &[]), "stops making sense");
    not_admitted(&one(&[], "wff ph", &[]), "begins with |-");
    not_admitted(&one(&[], "|- ( ph  -> ps )", &[]), "there is no symbol");
    not_admitted(&one(&[], "|- (ph -> ps)", &[]), "there is no symbol (ph");
    not_admitted(
        &one(&[], "|- x = y", &[("x", "z")]),
        "no variable of the statement",
    );
    not_admitted(&one(&[], "|- x = y", &[("x", "x")]), "from itself");
    not_admitted(&one(&[], "|- x = y", &[("x", "y"), ("y", "x")]), "twice");
    not_admitted(&one(&[], "|- ( ch -> ch )", &[]), "it is id of the library");
    not_admitted(
        &one(&["|- ch", "|- ( ch -> th )"], "|- th", &[]),
        "it is ax-mp of the library",
    );
    let deep = format!("|- {}ph", "-. ".repeat(1_000));
    not_admitted(&one(&[], &deep, &[]), "too many brackets");
    let same = vec![
        goal("g-a", &[], "|- -. ph", &[]),
        goal("g-b", &[], "|- -. ph", &[]),
    ];
    not_admitted(&game("", "", same, 0), "says the same");
    let twice = vec![
        goal("g-a", &[], "|- -. ph", &[]),
        goal("g-a", &[], "|- -. ps", &[]),
    ];
    not_admitted(&game("", "", twice, 0), "in use already");
    not_admitted(
        &game("", "", vec![goal("g-a", &[], "|- -. ph", &[])], 1),
        "more goals than there are",
    );
    for (more, why) in [
        ("x1 $p |- ph $= wph $.", "theorems cannot stand here"),
        ("ax-mp $a |- ph $.", "in use already"),
        ("$c ( $.", "in use already"),
        ("$[ other.mm $]", "cannot stand here"),
        ("$( open", "never ends"),
        ("${ x1 $e |- ph $.", "does not end with $}"),
        ("x1 $a |- ( ph $.", "stops making sense"),
        ("$v Qq $. x1 $a |- Qq $.", "has no type"),
    ] {
        not_admitted(
            &game("", more, vec![goal("g-a", &[], "|- -. ph", &[])], 0),
            why,
        );
    }
}

#[test]
fn each_kind_of_game_counts_in_its_way() {
    let given = ["|- ( ps -> ch )", "|- ph", "|- ( ph -> ps )"];
    let plan = |beat| {
        let goals = vec![
            goal("first", &given, "|- ch", &[]),
            goal("second", &given, "|- ( th -> ch )", &[]),
        ];
        game("ax-3", "", goals, beat)
    };
    let first = (0, "( ax-mp ) BCABEFGDG");
    let second = (1, "( wi ax-mp first ax-1 ) CDCHABCEFGJCDKI");
    // A relay counts what goes beyond the number to beat, and later proofs use earlier goals.
    assert_eq!(check(&plan(0), &answer(&[first, second])), Ok(2));
    assert_eq!(check(&plan(1), &answer(&[first, second])), Ok(1));
    assert_eq!(check(&plan(1), &answer(&[first])), Ok(0));
    refused(
        &plan(0),
        &answer(&[second, first]),
        "nothing before this proof is called first",
    );
    refused(&plan(0), &answer(&[first, first]), "proved twice");
    // Dealt out, each piece may use the goals before it, and proves its own goal and no other.
    let proof = family();
    let dealt = |piece, answer: &Json| proof.check(&plan(0), Some(piece), answer, None);
    assert_eq!(dealt(0, &answer(&[first])).unwrap(), 1);
    assert_eq!(dealt(1, &answer(&[second])).unwrap(), 1);
    assert!(dealt(0, &answer(&[second])).is_err());
    assert!(dealt(1, &answer(&[first])).is_err());
    assert!(dealt(2, &answer(&[first])).is_err());
    let picture = proof
        .picture(&plan(0), Some(1), &answer(&[second]))
        .unwrap();
    let text = picture.get("text").and_then(Json::as_str).unwrap();
    assert!(text.contains("pieces of others"), "{text}");
    assert!(proof.fits(Play::Sweep, &plan(0)).is_ok());
    assert!(proof.fits(Play::Sweep, &plan(1)).is_err());
    assert_eq!(proof.cut(&plan(0)).unwrap().count, 2);
    // A duel is about a claim, or a claim and its denial.
    assert!(proof.fits(Play::Duel, &plan(0)).is_err());
    let duel = game(
        "",
        "",
        vec![
            goal("claim", &[], "|- A. x x = (/)", &[]),
            goal("denial", &[], "|- -. A. x x = (/)", &[]),
        ],
        0,
    );
    assert!(proof.fits(Play::Duel, &duel).is_ok());
}

#[test]
fn the_library_can_be_searched() {
    let names = |query: &str| -> Vec<String> {
        let found = lookup(None, query, 2_000).unwrap();
        found.into_iter().map(|known| known.name).collect()
    };
    let mp = &lookup(None, "ax-mp", 1).unwrap()[0];
    assert_eq!(
        (mp.kind, &mp.needs[..]),
        ("axiom", &["wph", "wps", "min", "maj"].map(String::from)[..])
    );
    assert!(names("ax-m*").contains(&"ax-mp".to_owned()));
    // Any variables will do, and ? is any run of symbols.
    assert!(names("( ch -> ch )").contains(&"id".to_owned()));
    assert!(names("|- ( ? -> A. y ph )").contains(&"ax-5".to_owned()));
    assert!(lookup(None, "", 5).is_err());
    let params = game("ax-mp", "", vec![goal("g-a", &[], "|- -. ph", &[])], 0);
    assert!(lookup(Some(&params), "syl", 5).is_err());
}

#[test]
fn truth_tables_prove_what_they_can() {
    let find = |params: &Json| {
        let mut search = family().find(params, None, 1, None).unwrap();
        loop {
            let progress = search.step(1);
            if progress.over {
                return progress.best;
            }
        }
    };
    let logic = [
        "|- ( ( ph -> ps ) -> ( ( ( ph -> ch ) -> th ) -> ( ( ps -> ch ) -> th ) ) )",
        "|- ( ( ph \\/ ( ps /\\ ch ) ) <-> ( ( ph \\/ ps ) /\\ ( ch \\/ ( ph /\\ T. ) ) ) )",
        "|- ( ( ph \\/_ ps ) -> ( ( ps -/\\ ph ) /\\ ( ph \\/ ps \\/ F. ) ) )",
        "|- ( ( x = y /\\ -. x = y ) -> ( ph /\\ ps /\\ ch ) )",
    ];
    for show in logic {
        let params = game("", "", vec![goal("g-a", &[], show, &[])], 0);
        let found = find(&params).unwrap_or_else(|| panic!("{show}"));
        assert_eq!(check(&params, &found.answer), Ok(1));
        assert!(write_answer(&found.answer).unwrap().len() < 20_000);
    }
    let given = [
        "|- ( ph \\/ ps )",
        "|- -. ( ph /\\ ch )",
        "|- ( ps -> ch )",
        "|- ch",
    ];
    let puzzle = game(
        "",
        "",
        vec![goal("g-a", &given, "|- ( ps /\\ -. ph )", &[])],
        0,
    );
    assert_eq!(find(&puzzle).unwrap().score, 1);
    let wrong = game(
        "",
        "",
        vec![goal(
            "g-a",
            &[],
            "|- ( ( ph -> ps ) -> ( ps -> ( th -> ph ) ) )",
            &[],
        )],
        0,
    );
    assert!(find(&wrong).is_none());
}
