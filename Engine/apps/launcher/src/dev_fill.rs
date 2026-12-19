use std::path::Path;

use ssx_assets::app_folder::{AppFolder, dev};

use crate::mods_record::Records;

pub fn at_start(folder: &AppFolder) {
    let Some(app) = &folder.dev_copy_of else { return };
    if dev::filled(&folder.path) {
        return;
    }
    match fill(app, &folder.path) {
        Ok(lines) => {
            for line in lines {
                ssx_core::eprintln!("dev copy: {line}");
            }
        }
        Err(e) => {
            ssx_core::eprintln!("dev copy: not filled in from the player's folder, tried again at the next start: {e}")
        }
    }
}

pub fn fill(app: &Path, copy: &Path) -> Result<Vec<String>, String> {
    let (items, mut lines) = dev::fill_in(app, copy)?;
    let (records, note) = merge_records(app, copy)?;
    lines.extend(note);
    dev::mark_filled(copy)?;
    let mut done: Vec<String> = items.iter().map(|i| i.to_string()).collect();
    if records > 0 {
        done.push(format!("{records} record(s) in {}", crate::mods_record::FILE));
    }
    let what = if done.is_empty() { "nothing was missing".to_owned() } else { done.join(", ") };
    lines.insert(0, format!("filled in from {}: {what}", app.display()));
    Ok(lines)
}

fn merge_records(app: &Path, copy: &Path) -> Result<(usize, Option<String>), String> {
    let file = crate::mods_record::FILE;
    if std::fs::symlink_metadata(app.join(file)).is_err() {
        return Ok((0, None));
    }
    let (theirs, why) = Records::read(app);
    if let Some(why) = why {
        return Ok((0, Some(format!("the player's {file} is not carried over: {why}"))));
    }
    let (mut ours, why) = Records::read(copy);
    if let Some(why) = why {
        return Ok((0, Some(format!("the copy's {file} is left as it is: {why}"))));
    }
    let (_list, rows) = ssx_assets::content::mods::scan(copy);
    let mut added = 0;
    for record in theirs.iter() {
        if ours.get(&record.folder).is_some() {
            continue;
        }
        let same = rows.iter().any(|row| {
            row.folder.eq_ignore_ascii_case(&record.folder)
                && row
                    .package
                    .as_ref()
                    .is_ok_and(|m| m.resource.name == record.name && m.resource.version.to_string() == record.version)
        });
        if same {
            ours.insert(record.clone());
            added += 1;
        }
    }
    if added > 0 {
        ours.write(copy)?;
    }
    Ok((added, None))
}

#[cfg(test)]
mod tests;
