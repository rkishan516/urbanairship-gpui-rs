//! What a run writes into its folder, and how the next run into that folder starts without it.

use std::{collections::BTreeSet, fs, io, path::Path};

use serde_json::Value;

use crate::flow::is_file_name;

pub const RESULT: &str = "result.json";

pub fn picture(shot: &str) -> String {
    format!("{shot}.png")
}

pub fn tree(shot: &str) -> String {
    format!("tree-{shot}.json")
}

/// Removes the pictures, the trees and the result of an earlier run, which would pass for those of
/// this one. The shots of that run are the ones its result lists and the ones that have a tree.
/// Every other file stays.
pub fn remove_earlier(out: &Path) -> Result<(), String> {
    let mut shots = listed_shots(&out.join(RESULT));
    match fs::read_dir(out) {
        Ok(entries) => shots.extend(entries.flatten().filter_map(|entry| {
            let file = entry.file_name().into_string().ok()?;
            Some(
                file.strip_prefix("tree-")?
                    .strip_suffix(".json")?
                    .to_owned(),
            )
        })),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(format!("{} cannot be read: {error}", out.display())),
    }
    // The result goes last, so that a run that stops in between can be repeated.
    let files = shots
        .iter()
        .filter(|shot| is_file_name(shot))
        .flat_map(|shot| [picture(shot), tree(shot)])
        .chain([RESULT.to_owned()]);
    for file in files {
        let file = out.join(file);
        match fs::remove_file(&file) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                return Err(format!("{} cannot be removed: {error}", file.display()));
            }
            _ => {}
        }
    }
    Ok(())
}

fn listed_shots(result: &Path) -> BTreeSet<String> {
    let result: Value = fs::read(result)
        .ok()
        .and_then(|text| serde_json::from_slice(&text).ok())
        .unwrap_or_default();
    result["shots"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|shot| shot["name"].as_str().map(str::to_owned))
        .collect()
}
