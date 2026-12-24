//! The parts list of a release: what the ISO is made of. A thin ISO is the ISO without the bytes of
//! Arch's packages, and each `package` line says where one of them goes. `xtask` writes the list with
//! this file too, so it uses only std.

use std::collections::BTreeMap;

const HEADER: &str = "tessos-parts 1";
/// The end of the name of a parts list.
pub(crate) const PARTS: &str = ".parts";

/// A run of bytes in the ISO.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Span {
    pub offset: u64,
    pub len: u64,
}

/// A file and its SHA-256, in lower-case hexadecimal.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct File {
    pub name: String,
    pub size: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Package {
    /// Arch's repository, such as `extra`.
    pub repo: String,
    pub offset: u64,
    pub file: File,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Manifest {
    /// The tag of a release, or `nightly-` and the date and commit.
    pub version: String,
    pub commit: String,
    pub iso: File,
    pub thin: File,
    /// By offset, without overlaps.
    pub packages: Vec<Package>,
}

impl Manifest {
    pub(crate) fn parse(text: &str) -> Result<Manifest, String> {
        let mut lines = text.lines();
        if lines.next() != Some(HEADER) {
            return Err("this release needs another version of the ISO creator".into());
        }
        let mut single = BTreeMap::new();
        let mut packages = Vec::new();
        for line in lines.filter(|line| !line.is_empty()) {
            let words: Vec<&str> = line.split(' ').collect();
            match words[..] {
                ["package", repo, offset, size, sha256, name] => packages.push(Package {
                    repo: word(repo)?,
                    offset: number(offset)?,
                    file: file(name, size, sha256)?,
                }),
                [key @ ("version" | "commit"), value] => {
                    single.insert(
                        key,
                        File {
                            name: word(value)?,
                            ..File::default()
                        },
                    );
                }
                [key @ ("iso" | "thin"), size, sha256, name] => {
                    single.insert(key, file(name, size, sha256)?);
                }
                _ => return Err(format!("unknown line in the parts list: {line}")),
            }
        }
        let mut take = |key: &str| {
            single
                .remove(key)
                .ok_or_else(|| format!("the parts list has no {key}"))
        };
        let manifest = Manifest {
            version: take("version")?.name,
            commit: take("commit")?.name,
            iso: take("iso")?,
            thin: take("thin")?,
            packages,
        };
        let kept: u64 = manifest.thin_spans()?.iter().map(|span| span.len).sum();
        if kept != manifest.thin.size {
            return Err("the sizes in the parts list don't add up".into());
        }
        Ok(manifest)
    }

    /// The parts of the ISO that the thin ISO holds, one after the other.
    pub(crate) fn thin_spans(&self) -> Result<Vec<Span>, String> {
        let mut spans = Vec::new();
        let mut at = 0;
        for package in &self.packages {
            let end = package.offset.checked_add(package.file.size);
            let end = end.filter(|end| *end <= self.iso.size && package.offset >= at);
            let end = end.ok_or_else(|| format!("{} is out of place", package.file.name))?;
            if package.offset > at {
                spans.push(Span {
                    offset: at,
                    len: package.offset - at,
                });
            }
            at = end;
        }
        if self.iso.size > at {
            spans.push(Span {
                offset: at,
                len: self.iso.size - at,
            });
        }
        Ok(spans)
    }
}

impl std::fmt::Display for Manifest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(f, "{HEADER}")?;
        writeln!(f, "version {}\ncommit {}", self.version, self.commit)?;
        for (key, file) in [("iso", &self.iso), ("thin", &self.thin)] {
            writeln!(f, "{key} {} {} {}", file.size, file.sha256, file.name)?;
        }
        for Package { repo, offset, file } in &self.packages {
            let File { name, size, sha256 } = file;
            writeln!(f, "package {repo} {offset} {size} {sha256} {name}")?;
        }
        Ok(())
    }
}

fn number(text: &str) -> Result<u64, String> {
    text.parse()
        .map_err(|_| format!("`{text}` in the parts list is no number"))
}

fn file(name: &str, size: &str, sha256: &str) -> Result<File, String> {
    let hex = |b: u8| matches!(b, b'0'..=b'9' | b'a'..=b'f');
    if sha256.len() != 64 || !sha256.bytes().all(hex) {
        return Err(format!("`{sha256}` in the parts list is no checksum"));
    }
    Ok(File {
        name: word(name)?,
        size: number(size)?,
        sha256: sha256.into(),
    })
}

/// A word that is safe as a file name and in an address.
fn word(text: &str) -> Result<String, String> {
    let fine = |c: char| c.is_ascii_alphanumeric() || "-_.+:@".contains(c);
    if text.is_empty() || text.starts_with('.') || !text.chars().all(fine) {
        return Err(format!("`{text}` in the parts list is no name"));
    }
    Ok(text.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Manifest {
        let file = |name: &str, size| File {
            name: name.into(),
            size,
            sha256: "ab".repeat(32),
        };
        let package = |name: &str, offset, size| Package {
            repo: "extra".into(),
            offset,
            file: file(name, size),
        };
        Manifest {
            version: "v2026.12.24".into(),
            commit: "abc".into(),
            iso: file("tessos.iso", 100),
            thin: file("tessos.thin.iso", 60),
            packages: vec![
                package("a-1:2-1-any.pkg.tar.zst", 10, 30),
                package("b-1-1-any.pkg.tar.zst", 40, 10),
            ],
        }
    }

    #[test]
    fn reads_what_it_writes() {
        let manifest = sample();
        assert_eq!(Manifest::parse(&manifest.to_string()), Ok(manifest));
    }

    #[test]
    fn the_thin_iso_is_what_lies_between_the_packages() {
        let span = |offset, len| Span { offset, len };
        assert_eq!(sample().thin_spans(), Ok(vec![span(0, 10), span(50, 50)]));
    }

    #[test]
    fn refuses_parts_that_overlap_or_leave_the_iso() {
        let mut manifest = sample();
        manifest.packages[1].offset = 39;
        assert!(manifest.thin_spans().is_err());
        manifest.packages[1].offset = 91;
        assert!(manifest.thin_spans().is_err());
        manifest.packages[1].offset = u64::MAX;
        assert!(manifest.thin_spans().is_err());
        manifest = sample();
        manifest.thin.size = 61;
        assert!(Manifest::parse(&manifest.to_string()).is_err());
    }

    #[test]
    fn refuses_names_that_are_paths() {
        for name in ["../x", "a/b", "a\\b", "", ".."] {
            let mut manifest = sample();
            manifest.iso.name = name.into();
            assert!(Manifest::parse(&manifest.to_string()).is_err(), "{name}");
        }
    }
}
