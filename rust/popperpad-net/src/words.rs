//! Twelve words that stand for 128 random bits and a 4-bit check, in the common English list of BIP-39.

use popperpad_commons::value::bad;
use popperpad_core::Result;
use sha2::{Digest, Sha256};
use std::sync::LazyLock;

/// Bytes behind the words: 128 bits, the strength of the key they make.
pub const SIZE: usize = 16;
/// 128 bits and 4 check bits at 11 bits a word.
pub const COUNT: usize = 12;
/// Characters read from a person: twelve words of 8 letters with plenty of space between them.
const LONGEST: usize = 1_000;
/// This many letters are enough: no two words of the list share them.
const TELLING: usize = 4;

/// See `english.LICENSE` for its authors and terms.
static ENGLISH: LazyLock<Vec<&str>> =
    LazyLock::new(|| include_str!("english.txt").lines().collect());

#[must_use]
pub fn write(secret: &[u8; SIZE]) -> [&'static str; COUNT] {
    let bits = u128::from_be_bytes(*secret);
    let check = u32::from(Sha256::digest(secret)[0] >> 4);
    std::array::from_fn(|place| {
        // The last word holds the last 7 bits and the check.
        let number = match 128_u32.checked_sub(11 * (place as u32 + 1)) {
            Some(shift) => (bits >> shift) as u32 & 2_047,
            None => (bits as u32 & 127) << 4 | check,
        };
        ENGLISH[number as usize]
    })
}

/// What a person typed. Every error is one that can be shown to them.
pub fn read(text: &str) -> Result<[u8; SIZE]> {
    if text.len() > LONGEST {
        return bad("That is too long to be twelve words.");
    }
    let text = text.to_lowercase().replace(',', " ");
    let typed: Vec<&str> = text.split_whitespace().collect();
    if typed.len() != COUNT {
        let found = typed.len();
        return bad(format!("The backup has twelve words. This has {found}."));
    }
    let mut bits = 0_u128;
    let mut last = 0;
    for (place, word) in typed.iter().enumerate() {
        let Some(number) = number(word) else {
            let place = place + 1;
            return bad(format!(
                "Word {place} is not in the list of backup words. Check its spelling."
            ));
        };
        last = number;
        bits = match place {
            11 => bits << 7 | (number as u128) >> 4,
            _ => bits << 11 | number as u128,
        };
    }
    let secret = bits.to_be_bytes();
    if write(&secret)[COUNT - 1] != ENGLISH[last] {
        return bad(
            "Every word is known, but they do not belong together. Check the order, and look for a word swapped for \
             a similar one.",
        );
    }
    Ok(secret)
}

/// The place of a word in the list. The end may be left out after four letters.
fn number(typed: &str) -> Option<usize> {
    let place = ENGLISH.partition_point(|word| *word < typed);
    let found = *ENGLISH.get(place)?;
    (found == typed || typed.len() >= TELLING && found.starts_with(typed)).then_some(place)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn the_list_is_the_published_one() {
        let sum = hex::encode(Sha256::digest(include_bytes!("english.txt")));
        assert_eq!(
            sum,
            "2f5eed53a4727b4bf8880d8f3f199efc90e58503646d9ff8eff3a2ed3b24dbda"
        );
        assert_eq!(ENGLISH.len(), 2_048);
        assert!(ENGLISH.is_sorted());
        let starts: BTreeSet<&str> = ENGLISH
            .iter()
            .map(|word| &word[..word.len().min(TELLING)])
            .collect();
        assert_eq!(starts.len(), 2_048, "four letters tell every word");
    }

    #[test]
    fn known_words_and_bytes_belong_together() {
        // From the test vectors of BIP-39.
        for (secret, words) in [
            (
                "00000000000000000000000000000000",
                "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about",
            ),
            (
                "7f7f7f7f7f7f7f7f7f7f7f7f7f7f7f7f",
                "legal winner thank year wave sausage worth useful legal winner thank yellow",
            ),
            (
                "ffffffffffffffffffffffffffffffff",
                "zoo zoo zoo zoo zoo zoo zoo zoo zoo zoo zoo wrong",
            ),
            (
                "9e885d952ad362caeb4efe34a8e91bd2",
                "ozone drill grab fiber curtain grace pudding thank cruise elder eight picnic",
            ),
        ] {
            let mut bytes = [0; SIZE];
            hex::decode_to_slice(secret, &mut bytes).expect("16 bytes");
            assert_eq!(write(&bytes).join(" "), words);
            assert_eq!(read(words), Ok(bytes));
        }
    }

    #[test]
    fn people_type_words_in_their_own_way() {
        let secret = [7; SIZE];
        let words = write(&secret);
        let loose = format!("  {}\n", words.join(", ").to_uppercase());
        assert_eq!(read(&loose), Ok(secret));
        let short: Vec<&str> = words
            .iter()
            .map(|word| &word[..word.len().min(TELLING)])
            .collect();
        assert_eq!(read(&short.join(" ")), Ok(secret));
    }

    #[test]
    fn mistakes_are_caught_and_explained() {
        let words = write(&[7; SIZE]);
        let say = |text: &str| read(text).expect_err("a mistake").message;
        assert!(say("").contains("This has 0"));
        assert!(say(&words[..11].join(" ")).contains("This has 11"));
        assert!(say(&"a".repeat(LONGEST + 1)).contains("too long"));
        let mut wrong = words;
        wrong[4] = "aban";
        assert!(say(&wrong.join(" ")).contains("do not belong together"));
        for unknown in ["zzzz", "aba", "abandoned", "été", "\u{1F426}\u{1F426}"] {
            wrong[4] = unknown;
            assert!(say(&wrong.join(" ")).contains("Word 5"), "{unknown}");
        }
    }

    #[test]
    fn fifteen_of_sixteen_wrong_last_words_are_caught() {
        let words = write(&[3; SIZE]);
        let same_bits = ENGLISH.iter().filter(|last| {
            let mut other = words;
            other[COUNT - 1] = last;
            read(&other.join(" ")).is_ok()
        });
        assert_eq!(
            same_bits.count(),
            128,
            "one for each value of the last 7 bits"
        );
    }
}
