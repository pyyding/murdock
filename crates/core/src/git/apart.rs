use anyhow::{Context, Result, bail, ensure};

use super::{Git, args, not_a_rev};

impl Git {
    /// The files of `rev` that are something else on disk, each with its text there, and those that are on disk alone
    /// with none. Of all of them the ones `wanted` names by path, at most `most`, whose text there is at most
    /// `most_bytes` in all.
    pub(crate) fn apart(
        &self,
        rev: &str,
        most: usize,
        most_bytes: u64,
        wanted: &dyn Fn(&str) -> bool,
    ) -> Result<Vec<(String, Option<String>)>> {
        let there = self.rev(rev)?;
        let said =
            self.names(&args!["diff", "--raw", "--no-renames", "--no-ext-diff", "--no-abbrev", there])?;
        let mut out: Vec<(String, Option<String>)> = Vec::new();
        let mut ids = String::new();
        // `:100644 100644 <id there> <id here> M`, then the path.
        for pair in said.as_chunks::<2>().0.iter().filter(|p| wanted(&p[1])) {
            let words: Vec<&str> = pair[0].split(' ').collect();
            let [mode, _, id, _, how] = words[..] else { bail!("git diff says `{}`", pair[0]) };
            ensure!(how != "U", "{} is in conflict", pair[1]);
            let there = how != "A";
            ensure!(!there || mode.starts_with(":100"), "{} is no file at {rev}", pair[1]);
            if there {
                ids.push_str(id);
                ids.push('\n');
            }
            out.push((pair[1].clone(), there.then(String::new)));
        }
        let listed: std::collections::HashSet<String> = out.iter().map(|(path, _)| path.clone()).collect();
        let others = self.names(&args!["ls-files", "--others", "--exclude-standard"])?;
        out.extend(others.into_iter().filter(|p| wanted(p) && !listed.contains(p)).map(|p| (p, None)));
        ensure!(out.len() <= most, "{} files are apart from {rev}", out.len());
        let bytes = self.bytes_of(&ids)?;
        ensure!(bytes <= most_bytes, "{bytes} bytes are apart from {rev}");
        let mut texts = self.blobs(&ids)?.into_iter();
        for text in out.iter_mut().filter_map(|(_, text)| text.as_mut()) {
            *text = texts.next().context("git cat-file says too little")?;
        }
        Ok(out)
    }

    /// How big the blobs in `ids`, one to a line, are together.
    fn bytes_of(&self, ids: &str) -> Result<u64> {
        if ids.is_empty() {
            return Ok(0);
        }
        let said = self.output_of(&args!["cat-file", not_a_rev("--batch-check=%(objectsize)")], ids)?;
        ensure!(said.status.success(), "git cat-file: {}", String::from_utf8_lossy(&said.stderr).trim());
        let said = String::from_utf8_lossy(&said.stdout);
        let sizes =
            said.lines().map(|l| l.parse::<u64>().with_context(|| format!("git cat-file says `{l}`")));
        sizes.sum()
    }

    /// The text of each blob in `ids`, one to a line.
    fn blobs(&self, ids: &str) -> Result<Vec<String>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let said = self.output_of(&args!["cat-file", not_a_rev("--batch")], ids)?;
        ensure!(said.status.success(), "git cat-file: {}", String::from_utf8_lossy(&said.stderr).trim());
        let (mut rest, mut out) = (&said.stdout[..], Vec::new());
        while let Some(end) = rest.iter().position(|b| *b == b'\n') {
            let head = String::from_utf8_lossy(&rest[..end]);
            let size = head.split(' ').nth(2).and_then(|n| n.parse::<usize>().ok());
            let body = size.and_then(|size| rest.get(end + 1..end + 1 + size));
            let body = body.with_context(|| format!("git cat-file says `{head}`"))?;
            out.push(String::from_utf8_lossy(body).into_owned());
            rest = rest.get(end + 2 + body.len()..).unwrap_or_default();
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::temp_repo;
    use super::*;

    /// The text of the big file cannot be read, so whoever reads it before its size is asked says something else.
    #[test]
    fn what_is_too_big_is_not_read() {
        let (dir, g) = temp_repo();
        let text: String = (0..20_000u32).map(|n| format!("{}\n", n.wrapping_mul(2_654_435_761))).collect();
        std::fs::write(dir.path().join("big.json"), &text).unwrap();
        g.run(&args!["add", "-A"]).unwrap();
        g.run(&args!["commit", "-qm", "m"]).unwrap();
        std::fs::write(dir.path().join("big.json"), "{}\n").unwrap();
        let apart = |most: u64| g.apart("HEAD", 10, most, &|_| true).map_err(|e| e.to_string());
        let size = text.len() as u64;
        assert_eq!(apart(size), Ok(vec![("big.json".to_string(), Some(text))]));

        let id = g.run(&args!["rev-parse", "HEAD:big.json"]).unwrap();
        let object = dir.path().join(".git/objects").join(&id.trim()[..2]).join(&id.trim()[2..]);
        let bytes = std::fs::read(&object).unwrap();
        std::fs::remove_file(&object).unwrap();
        std::fs::write(&object, &bytes[..bytes.len() / 2]).unwrap();
        assert!(!apart(size).unwrap_err().contains("bytes are apart"));
        assert_eq!(apart(size - 1), Err(format!("{size} bytes are apart from HEAD")));
    }
}
