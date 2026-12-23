use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

use lockey_core::{Error, KdfCost, SealOptions, inspect, read_info, seal_folder, unseal};

/// Tiny KDF and chunk size so tests are fast and cross many chunk boundaries.
fn fast() -> SealOptions {
    SealOptions {
        chunk_size: 1024,
        kdf: KdfCost { m_cost_kib: 64, t_cost: 1, p_cost: 1 },
        zstd_level: 1,
    }
}

const PW: &[u8] = b"correct horse battery staple";

fn make_tree(root: &Path) -> PathBuf {
    let src = root.join("Rahasia Odin");
    fs::create_dir_all(src.join("sub/deeper")).unwrap();
    fs::create_dir_all(src.join("empty dir")).unwrap();
    fs::write(src.join("hello.txt"), "hai dari Asgard").unwrap();
    fs::write(src.join("empty.bin"), b"").unwrap();
    fs::write(src.join("sub/ᚱune ñame.txt"), "unicode ok").unwrap();
    // Incompressible-ish data spanning many 1 KiB chunks.
    let noise: Vec<u8> = (0u32..200_000).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
    fs::write(src.join("sub/deeper/noise.bin"), noise).unwrap();
    src
}

fn snapshot(dir: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    let mut map = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in fs::read_dir(&d).unwrap() {
            let p = e.unwrap().path();
            let rel = p.strip_prefix(dir).unwrap().to_path_buf();
            if p.is_dir() {
                map.insert(rel, None);
                stack.push(p);
            } else {
                map.insert(rel, Some(fs::read(&p).unwrap()));
            }
        }
    }
    map
}

fn sealed(tmp: &Path) -> (PathBuf, PathBuf) {
    let src = make_tree(tmp);
    let file = tmp.join("rahasia.lockey");
    seal_folder(&src, &file, PW, &fast()).unwrap();
    (src, file)
}

#[test]
fn seal_then_unseal_restores_identical_tree() {
    let tmp = tempfile::tempdir().unwrap();
    let (src, file) = sealed(tmp.path());

    let out = tmp.path().join("out");
    let r = unseal(&file, PW, &out).unwrap();
    assert!(!r.renamed);
    let restored = r.path;

    assert_eq!(restored, out.join("Rahasia Odin"));
    assert_eq!(snapshot(&src), snapshot(&restored));
    // No staging leftovers.
    assert_eq!(fs::read_dir(&out).unwrap().count(), 1);
}

#[test]
fn header_reveals_no_names_and_inspect_lists_them() {
    let tmp = tempfile::tempdir().unwrap();
    let (_, file) = sealed(tmp.path());

    let raw = fs::read(&file).unwrap();
    let contains = |needle: &[u8]| raw.windows(needle.len()).any(|w| w == needle);
    assert!(!contains(b"Rahasia"), "folder name leaked");
    assert!(!contains(b"hello.txt"), "file name leaked");

    let info = read_info(&file).unwrap();
    assert_eq!(info.slots.len(), 1);
    assert_eq!(info.slots[0].kind(), "password");

    let entries = inspect(&file, PW).unwrap();
    assert!(entries.iter().any(|e| e.path.ends_with("noise.bin") && e.size == 200_000));
    assert!(entries.iter().any(|e| e.path.ends_with("empty dir") && e.is_dir));
}

#[test]
fn wrong_password_is_rejected() {
    let tmp = tempfile::tempdir().unwrap();
    let (_, file) = sealed(tmp.path());
    assert!(matches!(inspect(&file, b"wrong password!"), Err(Error::WrongPassword)));
    assert!(matches!(unseal(&file, b"nope", &tmp.path().join("o")), Err(Error::WrongPassword)));
}

#[test]
fn tampering_and_truncation_are_detected() {
    let tmp = tempfile::tempdir().unwrap();
    let (_, file) = sealed(tmp.path());
    let raw = fs::read(&file).unwrap();

    let bad = tmp.path().join("bad.lockey");
    for (what, bytes) in [
        ("flip near end", {
            let mut b = raw.clone();
            let i = b.len() - 5;
            b[i] ^= 0x40;
            b
        }),
        ("flip in middle", {
            let mut b = raw.clone();
            let i = b.len() / 2;
            b[i] ^= 0x01;
            b
        }),
        ("truncated", raw[..raw.len() - 100].to_vec()),
        ("trailing junk", [raw.as_slice(), b"loki was here"].concat()),
    ] {
        fs::write(&bad, &bytes).unwrap();
        let got = inspect(&bad, PW);
        assert!(matches!(got, Err(Error::Tampered)), "{what}: {got:?}");

        let out = tmp.path().join(format!("out-{}", what.replace(' ', "-")));
        assert!(matches!(unseal(&bad, PW, &out), Err(Error::Tampered)), "{what}");
        assert_eq!(fs::read_dir(&out).unwrap().count(), 0, "{what}: nothing may be left behind");
    }
}

#[test]
fn not_a_lockey_file() {
    let tmp = tempfile::tempdir().unwrap();
    let f = tmp.path().join("x.lockey");
    fs::write(&f, b"just some text").unwrap();
    assert!(matches!(read_info(&f), Err(Error::NotLockey)));
}

#[test]
fn unseal_never_overwrites_existing_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let (src, file) = sealed(tmp.path());
    // Restore next to the still-present original.
    let r = unseal(&file, PW, tmp.path()).unwrap();
    assert!(r.renamed);
    assert_eq!(r.path, tmp.path().join("Rahasia Odin (2)"));
    assert_eq!(snapshot(&src), snapshot(&r.path));
}

#[test]
fn refuses_bad_destinations() {
    let tmp = tempfile::tempdir().unwrap();
    let (src, file) = sealed(tmp.path());
    assert!(matches!(
        seal_folder(&src, &src.join("inside.lockey"), PW, &fast()),
        Err(Error::InvalidInput(_))
    ));
    assert!(matches!(seal_folder(&src, &file, PW, &fast()), Err(Error::AlreadyExists(_))));
    assert!(matches!(
        seal_folder(&src.join("hello.txt"), &tmp.path().join("y.lockey"), PW, &fast()),
        Err(Error::NotAFolder(_))
    ));
}
