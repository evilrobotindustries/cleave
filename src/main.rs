use std::collections::BTreeSet;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

fn pad_width(file_size: u64, size: usize) -> usize {
    let est = (file_size as f64 / size as f64).ceil();
    (est.log10().floor() as usize + 1).max(3)
}

fn split_file(path: &Path, size: usize) -> io::Result<()> {
    let zip_path = format!("{}.zip", path.display());

    // Compress with max compression
    let status = Command::new("zip")
        .args(["-j", "-9", &zip_path, &path.to_string_lossy()])
        .status()?;
    if !status.success() {
        return Err(io::Error::new(io::ErrorKind::Other, "zip command failed"));
    }

    let zip_meta = fs::metadata(&zip_path)?;

    // Only split if compressed file exceeds the size
    if zip_meta.len() <= size as u64 {
        println!("Compressed {} ({} bytes, within {} byte limit)", path.display(), zip_meta.len(), size);
        return Ok(());
    }

    // Split the zip into chunks
    let width = pad_width(zip_meta.len(), size);
    let mut file = fs::File::open(&zip_path)?;
    let mut buf = vec![0u8; size];
    let mut idx: usize = 1;

    loop {
        let n = file.read(&mut buf)?;
        if n == 0 { break; }
        let out_path = format!("{}.{:0>width$}", zip_path, idx, width = width);
        fs::File::create(&out_path)?.write_all(&buf[..n])?;
        idx += 1;
    }

    // Clean up intermediate zip
    fs::remove_file(&zip_path)?;

    println!("Compressed & split {} into {} parts", path.display(), idx - 1);
    Ok(())
}

fn combine_files(base_path: &Path) -> io::Result<()> {
    // Look for <base_path>.zip.NNN parts
    let parent = match base_path.parent() {
        Some(p) if p.as_os_str().is_empty() => Path::new("."),
        Some(p) => p,
        None => Path::new("."),
    };
    let base_name_str = base_path.file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let zip_file_prefix = format!("{}.zip", base_name_str);

    let mut parts: Vec<(usize, PathBuf)> = Vec::new();

    for entry in fs::read_dir(parent)? {
        let entry = entry?;
        let p = entry.path();
        let file_name = entry.file_name().to_string_lossy().to_string();

        if let Some(rest) = file_name.strip_prefix(&format!("{}.", zip_file_prefix)) {
            if let Ok(n) = rest.parse::<usize>() {
                parts.push((n, p));
            }
        }
    }

    let needs_reassembly = !parts.is_empty();

    if needs_reassembly {
        parts.sort_by_key(|(n, _)| *n);

        // Check for gaps in the sequence
        let expected: Vec<usize> = (1..=parts.len()).collect();
        let actual: Vec<usize> = parts.iter().map(|(n, _)| *n).collect();
        if actual != expected {
            let missing: Vec<usize> = expected.into_iter().filter(|n| !actual.contains(n)).collect();
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("Missing part(s): {:?}", missing),
            ));
        }

        // Reassemble zip from parts
        let zip_path = parent.join(&zip_file_prefix);
        let mut out = fs::File::create(&zip_path)?;
        for (n, part_path) in &parts {
            let data = fs::read(part_path)?;
            out.write_all(&data)?;
            println!("  Combined part .{}", n);
        }
        drop(out);
    } else if !parent.join(&zip_file_prefix).exists() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("No zip or parts found for {}", base_path.display()),
        ));
    }

    // Extract
    let zip_path = parent.join(&zip_file_prefix);
    let dest_dir = parent.to_string_lossy();
    let zip_path_str = zip_path.to_string_lossy();
    let status = Command::new("unzip")
        .args(["-o", &*zip_path_str, "-d", &*dest_dir])
        .status()?;

    // Clean up zip
    fs::remove_file(&zip_path)?;

    if !status.success() {
        return Err(io::Error::new(io::ErrorKind::Other, "unzip command failed"));
    }

    // Clean up part files only on successful extract
    for (_, part_path) in &parts {
        fs::remove_file(part_path)?;
    }

    println!("Extracted {}", base_path.display());
    Ok(())
}

/// Derive the base name from a part file or base name.
/// "foo.patch.zip.001" -> "foo.patch"
/// "foo.patch.zip"     -> "foo.patch"
/// "foo.patch"         -> "foo.patch" (already a base name)
fn base_name(s: &str) -> &str {
    // Strip .zip.NNN suffix
    if let Some(zip_pos) = s.find(".zip.") {
        let after = &s[zip_pos + 5..];
        if after.chars().all(|c| c.is_ascii_digit()) {
            return &s[..zip_pos];
        }
    }
    // Strip .zip suffix
    s.strip_suffix(".zip").unwrap_or(s)
}

fn parse_size(s: &str) -> Result<usize, String> {
    let s = s.trim();
    let (num, mult) = if let Some(n) = s.strip_suffix("KB").or_else(|| s.strip_suffix("kb")) {
        (n.trim(), 1024)
    } else if let Some(n) = s.strip_suffix("MB").or_else(|| s.strip_suffix("mb")) {
        (n.trim(), 1024 * 1024)
    } else {
        (s, 1)
    };
    num.parse::<usize>()
        .map(|n| n * mult)
        .map_err(|e| format!("invalid size '{}': {}", s, e))
}

fn main() -> io::Result<()> {
    let args: Vec<String> = std::env::args().collect();

    let mut size: Option<usize> = None;
    let mut join = false;
    let mut files: Vec<&str> = Vec::new();

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--size" | "-s" => {
                i += 1;
                size = Some(match args.get(i) {
                    Some(v) => parse_size(v).map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?,
                    None => {
                        eprintln!("--size requires a value");
                        return Ok(());
                    }
                });
            }
            "join" if !join && files.is_empty() => join = true,
            arg if !arg.starts_with('-') => files.push(arg),
            _ => {
                eprintln!("Unknown option: {}", args[i]);
                eprintln!("Usage:");
                eprintln!("  cleave -s <size> <file> [file...]");
                eprintln!("  cleave join <file|part> [...]");
                eprintln!();
                eprintln!("  size: bytes (e.g. 3072) or with suffix (e.g. 3KB, 1MB)");
                return Ok(());
            }
        }
        i += 1;
    }

    if files.is_empty() || (!join && size.is_none()) {
        eprintln!("Usage:");
        eprintln!("  cleave -s <size> <file> [file...]");
        eprintln!("  cleave join <file|part> [...]");
        eprintln!();
        eprintln!("  size: bytes (e.g. 3072) or with suffix (e.g. 3KB, 1MB)");
        return Ok(());
    }

    if join {
        let bases: BTreeSet<&str> = files.iter().map(|f| base_name(f)).collect();
        for base in bases {
            combine_files(Path::new(base))?;
        }
    } else {
        for path in &files {
            split_file(Path::new(path), size.unwrap())?;
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    use std::sync::atomic::{AtomicU32, Ordering};
    static COUNTER: AtomicU32 = AtomicU32::new(0);

    fn test_dir() -> PathBuf {
        let id = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("cleave-test-{}-{}", std::process::id(), id));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn create_file(dir: &Path, name: &str, content: &[u8]) -> PathBuf {
        let path = dir.join(name);
        fs::write(&path, content).unwrap();
        path
    }

    /// Generate incompressible data using a simple LCG
    fn random_data(len: usize) -> Vec<u8> {
        let mut data = Vec::with_capacity(len);
        let mut state: u64 = 0xdeadbeef;
        for _ in 0..len {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            data.push((state >> 33) as u8);
        }
        data
    }

    #[test]
    fn test_base_name_from_part() {
        assert_eq!(base_name("foo.patch.zip.001"), "foo.patch");
        assert_eq!(base_name("foo.patch.zip.123"), "foo.patch");
    }

    #[test]
    fn test_base_name_from_zip() {
        assert_eq!(base_name("foo.patch.zip"), "foo.patch");
    }

    #[test]
    fn test_base_name_already_base() {
        assert_eq!(base_name("foo.patch"), "foo.patch");
    }

    #[test]
    fn test_base_name_dedup() {
        let inputs = vec![
            "foo.patch.zip.001",
            "foo.patch.zip.002",
            "bar.txt.zip.001",
            "bar.txt",
        ];
        let bases: BTreeSet<&str> = inputs.iter().map(|s| base_name(s)).collect();
        assert_eq!(bases, BTreeSet::from(["bar.txt", "foo.patch"]));
    }

    #[test]
    fn test_parse_size_bytes() {
        assert_eq!(parse_size("3072"), Ok(3072));
    }

    #[test]
    fn test_parse_size_kb() {
        assert_eq!(parse_size("3KB"), Ok(3 * 1024));
        assert_eq!(parse_size("3kb"), Ok(3 * 1024));
    }

    #[test]
    fn test_parse_size_mb() {
        assert_eq!(parse_size("1MB"), Ok(1024 * 1024));
        assert_eq!(parse_size("2mb"), Ok(2 * 1024 * 1024));
    }

    #[test]
    fn test_parse_size_invalid() {
        assert!(parse_size("abc").is_err());
    }

    #[test]
    fn test_split_and_join_large_file() {
        let dir = test_dir();
        let data = random_data(50_000);
        let file = create_file(&dir, "big.bin", &data);

        split_file(&file, 10_000).unwrap();

        // Original zip should be cleaned up, parts should exist
        assert!(!dir.join("big.bin.zip").exists());
        assert!(dir.join("big.bin.zip.001").exists());

        // Remove original before joining
        fs::remove_file(&file).unwrap();

        combine_files(&dir.join("big.bin")).unwrap();

        // Restored file should match original
        assert_eq!(fs::read(&file).unwrap(), data);
        // Parts should be cleaned up
        assert!(!dir.join("big.bin.zip.001").exists());

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn test_split_and_join_small_file() {
        let dir = test_dir();
        let data = b"hello world";
        let file = create_file(&dir, "tiny.txt", data);

        split_file(&file, 1_000_000).unwrap();

        // Should produce a single .zip, no parts
        assert!(dir.join("tiny.txt.zip").exists());
        assert!(!dir.join("tiny.txt.zip.001").exists());

        // Remove original before joining
        fs::remove_file(&file).unwrap();

        combine_files(&dir.join("tiny.txt")).unwrap();

        // Restored file should match original
        assert_eq!(fs::read(&file).unwrap(), data);
        // Zip should be cleaned up
        assert!(!dir.join("tiny.txt.zip").exists());

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn test_join_missing_parts() {
        let dir = test_dir();
        let data = random_data(50_000);
        let file = create_file(&dir, "gaps.bin", &data);

        split_file(&file, 10_000).unwrap();

        // Remove a middle part
        fs::remove_file(dir.join("gaps.bin.zip.002")).unwrap();

        let err = combine_files(&dir.join("gaps.bin")).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::NotFound);
        assert!(err.to_string().contains("Missing part"));

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn test_join_nothing_found() {
        let dir = test_dir();

        let err = combine_files(&dir.join("nonexistent.bin")).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::NotFound);

        fs::remove_dir_all(&dir).unwrap();
    }
}
