// The program's icon in Explorer, the taskbar and shortcuts on Windows: a build script's `include!`
// (apps/launcher/build.rs, apps/game/build.rs). It turns an .ico into a resource file (.res: each image an RT_ICON,
// and one RT_GROUP_ICON, id 1, naming them) in OUT_DIR and hands that to the linker; link.exe and lld-link take a .res
// as an input. No resource compiler and no crate is needed, so the build runs the same on any Windows machine and CI.
// Other targets (and the GNU toolchain's ld) are left as they were: the windows set their icon at run time there.

fn embed_exe_icon(ico_path: &std::path::Path) -> std::io::Result<()> {
    use std::io::Write as _;
    let mut out = std::io::stdout();
    writeln!(out, "cargo::rerun-if-changed={}", ico_path.display())?;
    let var = |name: &str| std::env::var(name).unwrap_or_default();
    if var("CARGO_CFG_TARGET_OS") != "windows" || var("CARGO_CFG_TARGET_ENV") != "msvc" {
        return Ok(());
    }
    let bad = |what: &str| std::io::Error::new(std::io::ErrorKind::InvalidData, format!("{}: {what}", ico_path.display()));
    let ico = std::fs::read(ico_path)?;
    let u16_at = |at: usize| ico.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
    if u16_at(0) != Some(0) || u16_at(2) != Some(1) {
        return Err(bad("not an .ico file"));
    }
    let count = u16_at(4).ok_or_else(|| bad("cut short"))?;
    let mut res = Vec::new();
    // a .res file opens with an empty entry
    resource(&mut res, 0, 0, 0, &[]);
    let mut group = vec![0, 0, 1, 0];
    group.extend(count.to_le_bytes());
    for i in 0..count {
        let at = 6 + 16 * usize::from(i);
        let entry = ico.get(at..at + 16).ok_or_else(|| bad("cut short"))?;
        let size = u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]]) as usize;
        let offset = u32::from_le_bytes([entry[12], entry[13], entry[14], entry[15]]) as usize;
        let image = ico.get(offset..offset + size).ok_or_else(|| bad("an image runs past the end"))?;
        let id = i + 1;
        // RT_ICON, moveable and discardable
        resource(&mut res, 3, id, 0x1010, image);
        // the group's entry: the .ico's (width, height, colours, reserved, planes, bits, size), then the image's id;
        // a plane count of 0 (some writers' choice) is written as 1
        group.extend(&entry[..4]);
        group.extend(u16::max(u16::from_le_bytes([entry[4], entry[5]]), 1).to_le_bytes());
        group.extend(&entry[6..12]);
        group.extend(id.to_le_bytes());
    }
    // RT_GROUP_ICON, id 1: the program's icon is the group with the lowest id
    resource(&mut res, 14, 1, 0x1030, &group);
    let path = std::path::PathBuf::from(var("OUT_DIR")).join("exe-icon.res");
    std::fs::write(&path, res)?;
    writeln!(out, "cargo::rustc-link-arg-bins={}", path.display())
}

fn resource(res: &mut Vec<u8>, kind: u16, id: u16, flags: u16, data: &[u8]) {
    res.extend((data.len() as u32).to_le_bytes());
    // the header's size: these fields, with the type and the name as numbers
    res.extend(32u32.to_le_bytes());
    res.extend([0xff, 0xff]);
    res.extend(kind.to_le_bytes());
    res.extend([0xff, 0xff]);
    res.extend(id.to_le_bytes());
    // data version, memory flags, language (neutral), version, characteristics
    res.extend(0u32.to_le_bytes());
    res.extend(flags.to_le_bytes());
    res.extend(0u16.to_le_bytes());
    res.extend(0u32.to_le_bytes());
    res.extend(0u32.to_le_bytes());
    res.extend(data);
    res.resize(res.len().next_multiple_of(4), 0);
}
