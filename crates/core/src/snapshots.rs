/// Un snapshot en el pendrive. `verified` = existe su `.sha256` (se escribe al final: indica que terminó).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub name: String,
    pub size_bytes: u64,
    pub epoch: i64,
    pub with_images: bool,
    pub verified: bool,
}

const EXT: &str = ".holosbackup.tar";

/// Interpreta `ls -l --time-style=+%s`.
pub fn parse_listing(listing: &str) -> Vec<Snapshot> {
    let mut files: Vec<(String, u64, i64)> = Vec::new();
    for line in listing.lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() < 6 {
            continue;
        }
        let (Ok(size), Ok(epoch)) = (f[4].parse::<u64>(), f[5].parse::<i64>()) else { continue };
        files.push((f[6..].join(" "), size, epoch));
    }
    let has = |n: &str| files.iter().any(|(name, ..)| name == n);
    let mut snaps: Vec<Snapshot> = files
        .iter()
        .filter(|(n, ..)| n.ends_with(EXT))
        .map(|(n, size, epoch)| Snapshot {
            name: n.clone(),
            size_bytes: *size,
            epoch: *epoch,
            with_images: n.contains("-imagenes"),
            verified: has(&format!("{n}.sha256")),
        })
        .collect();
    snaps.sort_by(|a, b| b.name.cmp(&a.name));
    snaps
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_snapshots_and_verification() {
        let ls = "total 3\n\
-rwxrwxrwx 1 root root 382000000 1765700000 2026-12-14_0744.holosbackup.tar\n\
-rwxrwxrwx 1 root root 90 1765700100 2026-12-14_0744.holosbackup.tar.sha256\n\
-rwxrwxrwx 1 root root 1500000000 1765700200 2026-12-14_0744-imagenes.holosbackup.tar\n\
-rwxrwxrwx 1 root root 380000000 1765800000 2026-12-15_0300.holosbackup.tar\n\
-rwxrwxrwx 1 root root 0 1765800000 .holos-respaldos\n";
        let s = parse_listing(ls);
        assert_eq!(s.len(), 3);
        assert_eq!(s[0].name, "2026-12-15_0300.holosbackup.tar");
        assert!(!s[0].verified, "sin .sha256 no está terminado");
        assert!(s.iter().find(|x| x.name.starts_with("2026-12-14_0744.")).unwrap().verified);
        assert!(s.iter().any(|x| x.with_images));
    }

    #[test]
    fn ignores_noise() {
        assert!(parse_listing("ls: cannot access '/mnt/d': No such file or directory").is_empty());
    }
}
