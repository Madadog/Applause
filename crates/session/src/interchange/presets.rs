//! **What a plugin had to say about itself, as a file**: a VST3's `.vstpreset` and a CLAP's
//! `.clap-preset`.
//!
//! A `.vstpreset` is `VST3`, a version, the plugin's class in 32 letters and where the list
//! of parts is; then the parts, `Comp` for the plugin and `Cont` for its controls; then that
//! list. All numbers are little-endian. A `.clap-preset` as Bitwig writes it is `clap`, the
//! plugin's name with its length before it, big-endian, and the state.
//!
//! What the host here keeps of a VST3 is those same two parts behind one another
//! (`applause_hosts`' `vst3_host::save_state`).

/// What the host's own chunk begins with.
const OURS: &[u8; 4] = b"AV3S";
const HEADER: usize = 48;

pub fn vst3_to_file(uid: &str, chunk: &[u8]) -> Option<Vec<u8>> {
    let (head, rest) = chunk.split_at_checked(4)?;
    let (comp, rest) = counted(rest)?;
    let (cont, _) = counted(rest)?;
    if head != OURS || uid.len() != 32 || !uid.is_ascii() {
        return None;
    }
    let mut out = b"VST3".to_vec();
    out.extend(1i32.to_le_bytes());
    out.extend(uid.to_uppercase().as_bytes());
    out.extend(((HEADER + comp.len() + cont.len()) as i64).to_le_bytes());
    out.extend(comp);
    out.extend(cont);
    let parts = [(b"Comp", HEADER, comp.len()), (b"Cont", HEADER + comp.len(), cont.len())];
    let there = || parts.iter().filter(|p| p.2 > 0 || p.0 == b"Comp");
    out.extend(b"List");
    out.extend((there().count() as i32).to_le_bytes());
    for (name, at, len) in there() {
        out.extend(*name);
        out.extend((*at as i64).to_le_bytes());
        out.extend((*len as i64).to_le_bytes());
    }
    Some(out)
}

/// The host's chunk of what is in such a file.
pub fn vst3_of_file(file: &[u8]) -> Option<Vec<u8>> {
    if file.get(..4)? != b"VST3" {
        return None;
    }
    let long = |at: usize| -> Option<usize> {
        let bytes = file.get(at..at.checked_add(8)?)?;
        usize::try_from(i64::from_le_bytes(bytes.try_into().ok()?)).ok()
    };
    let list = long(40)?;
    let count = file.get(list.checked_add(4)?..list.checked_add(8)?)?;
    let count = u32::from_le_bytes(count.try_into().ok()?).min(64) as usize;
    let part = |name: &[u8]| {
        (0..count).map(|k| list + 8 + k * 20).find_map(|at| {
            let here = file.get(at..at + 4)? == name;
            let (from, len) = (long(at + 4)?, long(at + 12)?);
            here.then(|| file.get(from..from.checked_add(len)?)).flatten()
        })
    };
    if file.get(list..list + 4)? != b"List" {
        return None;
    }
    let mut out = OURS.to_vec();
    for part in [part(b"Comp")?, part(b"Cont").unwrap_or_default()] {
        out.extend(u32::try_from(part.len()).ok()?.to_le_bytes());
        out.extend(part);
    }
    Some(out)
}

pub fn clap_to_file(id: &str, state: &[u8]) -> Vec<u8> {
    let mut out = b"clap".to_vec();
    out.extend((id.len() as u32).to_be_bytes());
    out.extend(id.as_bytes());
    out.extend(state);
    out
}

/// The state in such a file, or all of it where it has no such beginning.
pub fn clap_of_file(file: &[u8]) -> Vec<u8> {
    let state = || {
        let rest = file.strip_prefix(b"clap")?;
        let (len, rest) = rest.split_at_checked(4)?;
        let len = u32::from_be_bytes(len.try_into().ok()?) as usize;
        let (id, state) = rest.split_at_checked(len)?;
        std::str::from_utf8(id).ok()?;
        Some(state.to_vec())
    };
    state().unwrap_or_else(|| file.to_vec())
}

/// So many bytes after the number that says how many, and what follows them.
fn counted(bytes: &[u8]) -> Option<(&[u8], &[u8])> {
    let (len, rest) = bytes.split_at_checked(4)?;
    rest.split_at_checked(u32::from_le_bytes(len.try_into().ok()?) as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    const UID: &str = "0123456789abcdef0123456789abcdef";

    fn chunk(comp: &[u8], cont: &[u8]) -> Vec<u8> {
        let len = |x: &[u8]| (x.len() as u32).to_le_bytes();
        [&OURS[..], &len(comp), comp, &len(cont), cont].concat()
    }

    #[test]
    fn a_vst3_comes_back_from_its_file() {
        for (comp, cont) in [(&b"component"[..], &b"controls"[..]), (b"only this", b""), (b"", b"")] {
            let ours = chunk(comp, cont);
            let file = vst3_to_file(UID, &ours).unwrap();
            assert_eq!(&file[8..40], UID.to_uppercase().as_bytes());
            assert_eq!(vst3_of_file(&file), Some(ours));
        }
        // By the letter, as the SDK has it.
        let file = vst3_to_file(UID, &chunk(b"AB", b"C")).unwrap();
        assert_eq!(file.len(), 48 + 3 + 8 + 2 * 20);
        assert_eq!((&file[40..48], &file[48..51]), (&51i64.to_le_bytes()[..], &b"ABC"[..]));
        assert_eq!((&file[51..55], &file[59..63]), (&b"List"[..], &b"Comp"[..]));
    }

    #[test]
    fn a_clap_comes_back_from_its_file_and_from_one_with_no_head() {
        let file = clap_to_file("org.some.synth", b"state");
        assert_eq!(&file[..8], b"clap\0\0\0\x0e");
        assert_eq!(clap_of_file(&file), b"state");
        assert_eq!(clap_of_file(b"clapped out"), b"clapped out");
    }

    #[test]
    fn what_is_cut_short_is_nothing() {
        let file = vst3_to_file(UID, &chunk(b"component", b"controls")).unwrap();
        for len in 0..file.len() {
            let _ = vst3_of_file(&file[..len]);
        }
        assert_eq!(vst3_of_file(&file[..60]), None);
        assert_eq!(vst3_to_file(UID, b"AV3S\xff\xff\xff\xff"), None);
        assert_eq!(vst3_to_file("short", &chunk(b"", b"")), None);
    }
}
