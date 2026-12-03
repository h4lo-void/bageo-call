// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The `opencc` table of the data pack: the OpenCC dictionary files the agent
//! converts Chinese scripts with (`crates/agent/data/opencc/*.txt`), one row
//! per file, id the file name, field `body` the file's text exactly as it is
//! (comments, `# @reverse-prefer:` lines and line order included).
//!
//! Only the files in [OPENCC_FILES] are read, by name: nothing else in the
//! folder is looked at.

use std::fs;
use std::path::Path;

use serde_json::Value as Json;

use super::{Row, MAX_WORDS_FILE_BYTES};

/// The table of OpenCC dictionary files.
pub const OPENCC_TABLE: &str = "opencc";

/// The dictionary files the pack holds (what `zh_convert` reads).
pub const OPENCC_FILES: [&str; 7] = [
    "STCharacters.txt",
    "STPhrases.txt",
    "TSCharacters.txt",
    "TSPhrases.txt",
    "TWVariants.txt",
    "TWVariantsPhrases.txt",
    "TWVariantsRevPhrases.txt",
];

/// One dictionary file.
#[derive(Debug, Clone, PartialEq)]
pub struct OpenCcFile {
    /// The file name (`STCharacters.txt`), the row id.
    pub name: String,
    /// The file's text, untouched.
    pub body: String,
}

/// The seven files of [OPENCC_FILES] in `dir`, in that order. A file that is
/// missing, too large or not UTF-8 is an error.
pub fn load_opencc(dir: &Path) -> Result<Vec<OpenCcFile>, String> {
    let mut out = Vec::with_capacity(OPENCC_FILES.len());
    for name in OPENCC_FILES {
        let path = dir.join(name);
        let len = fs::metadata(&path).map_err(|e| format!("{name}: {e}"))?.len();
        if len > MAX_WORDS_FILE_BYTES {
            return Err(format!("{name}: {len} bytes, more than {MAX_WORDS_FILE_BYTES}"));
        }
        let bytes = fs::read(&path).map_err(|e| format!("{name}: {e}"))?;
        let body = String::from_utf8(bytes).map_err(|_| format!("{name}: not UTF-8"))?;
        out.push(OpenCcFile { name: name.to_string(), body });
    }
    Ok(out)
}

/// The `opencc` table's rows for `files`.
pub fn opencc_rows(files: &[OpenCcFile]) -> Vec<Row> {
    files.iter().map(|f| Row { id: f.name.clone(), fields: vec![("body".to_string(), Json::String(f.body.clone()))] }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vpk::{build_core_with, WordList};
    use cretula::frozen::pack::{Frozen, OpenCheck, ValueRef};
    use std::sync::Arc;

    fn agent_dir() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../agent/data/opencc")
    }

    #[test]
    fn the_files_read_back_byte_for_byte_in_the_pack() {
        let files = load_opencc(&agent_dir()).unwrap();
        assert_eq!(files.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), OPENCC_FILES);
        let words: Vec<WordList> = Vec::new();
        let bytes = build_core_with(&words, &[], &files).unwrap();
        assert_eq!(build_core_with(&words, &[], &files).unwrap(), bytes);
        let pack = Frozen::open(Arc::from(bytes), OpenCheck::Full).unwrap();
        pack.selftest().unwrap();
        assert_eq!(pack.table(OPENCC_TABLE).unwrap().len(), files.len());
        for f in &files {
            let row = pack.get(OPENCC_TABLE, &f.name).unwrap().unwrap();
            assert!(matches!(row.field("body").unwrap().unwrap(), ValueRef::Str(s) if s.as_bytes() == f.body.as_bytes()), "{}", f.name);
        }
        let raw = fs::read(agent_dir().join("TWVariants.txt")).unwrap();
        assert!(String::from_utf8(raw).unwrap().contains("# @reverse-prefer:"));
    }

    #[test]
    fn only_the_named_files_are_read() {
        let dir = std::env::temp_dir().join(format!("bageo-vpk-opencc-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        assert!(load_opencc(&dir).unwrap_err().contains("STCharacters.txt"));
        for n in OPENCC_FILES {
            fs::write(dir.join(n), format!("# {n}\n")).unwrap();
        }
        fs::write(dir.join("Other.txt"), b"not read").unwrap();
        assert_eq!(load_opencc(&dir).unwrap().len(), OPENCC_FILES.len());
        fs::write(dir.join("TSPhrases.txt"), [0xff, 0xfe]).unwrap();
        assert!(load_opencc(&dir).unwrap_err().contains("TSPhrases.txt"));
        let _ = fs::remove_dir_all(&dir);
    }
}
