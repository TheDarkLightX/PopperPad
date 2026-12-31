//! Files that somebody else keeps for the owner.
//!
//! A request to keep a file names all its pieces in public, so anybody can fetch them. So only a locked copy ever leaves
//! this computer: ChaCha20 with a key that is used for one file and follows from the owner's twelve words. The names of
//! the pieces already prove that nobody changed them, so the lock needs no proof of its own. How long a file is stays
//! visible, what it is called does not.

use chacha20::cipher::{KeyIvInit, StreamCipher};
use chacha20::ChaCha20;
use popperpad_commons::{Error, Result};
use popperpad_net::Me;

/// A random number in front of the locked bytes. It decides the key, so that no two files ever share one.
pub const HEAD: usize = 32;

fn turn(me: &Me, head: &[u8; HEAD], data: &mut [u8]) {
    let key = me.private(&format!("file {}", hex::encode(head)));
    // Every key is used once, so its count can start from zero.
    ChaCha20::new(&key.into(), &[0; 12].into()).apply_keystream(data);
}

/// What others get to keep.
pub fn lock(me: &Me, data: &[u8]) -> Result<Vec<u8>> {
    let mut head = [0; HEAD];
    getrandom::fill(&mut head).map_err(|error| Error::new("OSError", error.to_string()))?;
    let mut out = head.to_vec();
    out.extend_from_slice(data);
    turn(me, &head, &mut out[HEAD..]);
    Ok(out)
}

/// The file again, for the person who locked it. Anybody else gets noise.
pub fn unlock(me: &Me, locked: &[u8]) -> Result<Vec<u8>> {
    let (head, rest) = locked
        .split_first_chunk::<HEAD>()
        .ok_or_else(|| Error::value("this is not one of our locked files"))?;
    let mut out = rest.to_vec();
    turn(me, head, &mut out);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_owner_reads_a_locked_file() {
        let (ana, ben) = (Me::for_tests([1; 16]), Me::for_tests([2; 16]));
        let diary = b"dear diary, nobody may read this".repeat(100);
        let locked = lock(&ana, &diary).expect("a locked file");
        assert_eq!(locked.len(), diary.len() + HEAD);
        assert!(!locked.windows(5).any(|part| part == b"diary"));
        assert_eq!(unlock(&ana, &locked).expect("the file"), diary);
        assert_ne!(unlock(&ben, &locked).expect("noise"), diary);
        // The same file twice looks like two files.
        assert_ne!(lock(&ana, &diary).expect("a locked file"), locked);
        assert!(unlock(&ana, &locked[..HEAD - 1]).is_err());
    }
}
