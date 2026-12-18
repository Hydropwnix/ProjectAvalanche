use std::ffi::{OsStr, OsString};
use std::fs;
use std::io;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::path::{Path, PathBuf};

use super::{Drive, FileSystem, Personal, Volume};

#[derive(Clone, Debug, PartialEq, Eq)]
struct Mount {
    device: String,
    at: PathBuf,
    noexec: bool,
    kind: String,
    source: PathBuf,
}

fn mounts(text: &[u8]) -> Vec<Mount> {
    text.split(|b| *b == b'\n').filter_map(mount).collect()
}

fn mount(line: &[u8]) -> Option<Mount> {
    let mut fields = line.split(|b| *b == b' ');
    let device = fields.nth(2)?;
    let at = path(fields.nth(1)?);
    let options = fields.next()?;
    fields.find(|field| *field == b"-")?;
    let kind = fields.next()?;
    let source = path(fields.next().unwrap_or_default());
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    let noexec = options.split(|b| *b == b',').any(|option| option == b"noexec");
    at.is_absolute().then(|| Mount { device: text(device), at, noexec, kind: text(kind), source })
}

fn path(field: &[u8]) -> PathBuf {
    let mut out = Vec::with_capacity(field.len());
    let mut rest = field;
    while let [first, tail @ ..] = rest {
        let octal = |digits: &[u8]| {
            digits.iter().try_fold(0u16, |n, d| matches!(d, b'0'..=b'7').then(|| n * 8 + u16::from(d - b'0')))
        };
        match tail.get(..3).filter(|_| *first == b'\\').and_then(octal).and_then(|n| u8::try_from(n).ok()) {
            Some(byte) => {
                out.push(byte);
                rest = &tail[3..];
            }
            None => {
                out.push(*first);
                rest = tail;
            }
        }
    }
    OsString::from_vec(out).into()
}

fn mount_of<'a>(mounts: &'a [Mount], path: &Path) -> Option<&'a Mount> {
    mounts.iter().filter(|m| path.starts_with(&m.at)).max_by_key(|m| m.at.components().count())
}

fn here(path: &Path) -> Option<Mount> {
    mount_of(&mounts(&fs::read("/proc/self/mountinfo").ok()?), path).cloned()
}

// PORT(choice): the network file systems of the kernel and the FUSE programs that stand for a server; a new one is
// taken for a local drive, and the write test still decides. The console had its own disk.
fn is_network(kind: &str) -> bool {
    const NETWORK: [&str; 13] =
        ["nfs", "nfs4", "cifs", "smb3", "smbfs", "ncpfs", "afs", "ceph", "9p", "davfs", "lustre", "glusterfs", "coda"];
    const FUSE: [&str; 10] =
        ["sshfs", "rclone", "davfs2", "davfs", "s3fs", "glusterfs", "curlftpfs", "gvfsd-fuse", "smbnetfs", "kio-fuse"];
    NETWORK.contains(&kind) || kind.strip_prefix("fuse.").is_some_and(|program| FUSE.contains(&program))
}

fn drive_of(mount: &Mount) -> Drive {
    if is_network(&mount.kind) {
        Drive::Network
    } else if matches!(mount.kind.as_str(), "tmpfs" | "ramfs") {
        Drive::Memory
    } else if device(mount).is_some_and(|device| is_removable(&device, 0)) {
        Drive::Removable
    } else {
        Drive::Fixed
    }
}

fn device(mount: &Mount) -> Option<PathBuf> {
    let number = match mount.device.strip_prefix("0:") {
        None => mount.device.clone(),
        Some(_) => {
            let device = fs::metadata(mount.source.starts_with("/dev").then_some(&mount.source)?).ok()?;
            let number = device.file_type().is_block_device().then(|| device.rdev())?;
            format!("{}:{}", libc::major(number), libc::minor(number))
        }
    };
    fs::canonicalize(Path::new("/sys/dev/block").join(number)).ok()
}

fn is_removable(device: &Path, depth: u8) -> bool {
    const DEEPEST: u8 = 4;
    let usb = |part: &OsStr| part.as_bytes().strip_prefix(b"usb").is_some_and(|n| n.iter().all(u8::is_ascii_digit));
    let says = |dir: &Path| fs::read(dir.join("removable")).is_ok_and(|text| text.trim_ascii() == b"1");
    if device.components().any(|part| usb(part.as_os_str())) || says(device) || device.parent().is_some_and(says) {
        return true;
    }
    let Ok(made_of) = fs::read_dir(device.join("slaves")) else { return false };
    let mut made_of = made_of.flatten().filter_map(|entry| fs::canonicalize(entry.path()).ok());
    depth < DEEPEST && made_of.any(|device| is_removable(&device, depth + 1))
}

pub fn drive(path: &Path) -> Drive {
    here(path).map_or(Drive::Fixed, |mount| drive_of(&mount))
}

pub fn volume(dir: &Path) -> io::Result<Volume> {
    let free = ssx_files::free_space(dir)?;
    let mount = here(dir);
    let kind = match mount.as_ref().map(|m| m.kind.as_str()) {
        Some("vfat" | "msdos") => FileSystem::Fat32,
        Some("exfat" | "fuse.exfat") => FileSystem::ExFat,
        _ => FileSystem::Other,
    };
    Ok(Volume {
        drive: mount.as_ref().map_or(Drive::Fixed, drive_of),
        kind,
        free,
        starts_programs: !mount.is_some_and(|m| m.noexec),
        keeps_rights: kind == FileSystem::Other,
    })
}

pub fn same_volume(a: &Path, b: &Path) -> io::Result<bool> {
    let (here, there) = (here(a), here(b));
    let mounted = |mount: &Option<Mount>| mount.as_ref().map(|m| m.at.clone());
    Ok(fs::metadata(a)?.dev() == fs::metadata(b)?.dev() && mounted(&here) == mounted(&there))
}

pub fn system_folders() -> Vec<PathBuf> {
    ["/usr", "/bin", "/sbin", "/lib", "/lib64", "/etc", "/boot", "/dev", "/proc", "/sys"].map(PathBuf::from).into()
}

fn variable(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).map(PathBuf::from).filter(|path| path.is_absolute())
}

pub fn personal_folders() -> Vec<(Personal, PathBuf)> {
    let Some(home) = variable("HOME") else { return Vec::new() };
    let config = variable("XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config"));
    let mut folders = user_dirs(&fs::read(config.join("user-dirs.dirs")).unwrap_or_default(), &home);
    if !folders.iter().any(|(what, _)| *what == Personal::Desktop) {
        folders.push((Personal::Desktop, home.join("Desktop")));
    }
    folders
}

fn user_dirs(text: &[u8], home: &Path) -> Vec<(Personal, PathBuf)> {
    let line = |line: &[u8]| {
        let line = line.trim_ascii();
        let names = [(Personal::Desktop, "XDG_DESKTOP_DIR="), (Personal::Documents, "XDG_DOCUMENTS_DIR=")];
        let (what, value) =
            names.into_iter().find_map(|(what, name)| Some((what, line.strip_prefix(name.as_bytes())?)))?;
        let value = value.strip_prefix(b"\"")?.strip_suffix(b"\"")?;
        let (below_home, value) = match value.strip_prefix(b"$HOME") {
            Some(rest) => (true, rest.strip_prefix(b"/").unwrap_or(rest)),
            None => (false, value),
        };
        let mut bytes = value.iter();
        let mut path = Vec::new();
        while let Some(byte) = bytes.next() {
            path.push(*if *byte == b'\\' { bytes.next()? } else { byte });
        }
        let path = PathBuf::from(OsString::from_vec(path));
        let path = if below_home { home.join(path) } else { path };
        (path.is_absolute() && path != home).then_some((what, path))
    };
    text.split(|b| *b == b'\n').filter_map(line).collect()
}

pub fn synced(_: &Path) -> bool {
    false
}

pub fn link_handler_folder() -> Option<PathBuf> {
    None
}

pub fn player_folder() -> Option<PathBuf> {
    let data = variable("XDG_DATA_HOME").or_else(|| Some(variable("HOME")?.join(".local/share")))?;
    Some(data.join("project-avalanche"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TABLE: &[u8] = b"22 1 0:21 /@ / rw,noatime shared:1 - btrfs /dev/mapper/luks-1 rw,subvol=/@
30 22 8:17 / /run/media/me/My\\040Stick rw,nosuid shared:2 master:1 - vfat /dev/sdb1 rw
31 22 0:50 / /mnt/nas rw - nfs4 nas:/games rw
32 22 0:51 / /mnt/ssh rw - fuse.sshfs me@host:/ rw
33 22 0:52 / /tmp rw,nosuid,noexec - tmpfs tmpfs rw
34 22 0:53 / /mnt/auto rw - autofs auto rw
35 34 0:54 / /mnt/auto rw - cifs //nas/share rw
broken
36 22 8:1 / relative rw - ext4 /dev/sda1 rw
";

    #[test]
    fn the_mount_table_says_what_a_folder_is_on() {
        let table = mounts(TABLE);
        assert_eq!(table.len(), 7, "the two broken lines are passed over");
        let kind = |path: &str| mount_of(&table, Path::new(path)).map(|m| (m.kind.as_str(), m.noexec));
        assert_eq!(kind("/home/me/Games"), Some(("btrfs", false)));
        assert_eq!(kind("/run/media/me/My Stick/games"), Some(("vfat", false)));
        assert_eq!(kind("/run/media/me/My Stickers"), Some(("btrfs", false)), "a name that only begins the same");
        assert_eq!(kind("/tmp/a"), Some(("tmpfs", true)));
        assert_eq!(kind("/mnt/auto/x"), Some(("cifs", false)), "the one mounted last at a place");
        let drive = |path: &str| drive_of(mount_of(&table, Path::new(path)).unwrap());
        assert_eq!(drive("/mnt/nas/a"), Drive::Network);
        assert_eq!(drive("/mnt/ssh/a"), Drive::Network);
        assert_eq!(drive("/mnt/auto/a"), Drive::Network);
        assert_eq!(drive("/tmp/a"), Drive::Memory);
        assert_eq!(mount_of(&[], Path::new("/")), None);
    }

    #[test]
    fn a_path_of_the_table_is_read_as_the_kernel_wrote_it() {
        let cases: [(&[u8], &[u8]); 6] = [
            (b"/a\\040b\\011c\\134d", b"/a b\tc\\d"),
            (b"/\\04", b"/\\04"),
            (b"/\\777", b"/\\777"),
            (b"/\\xyz", b"/\\xyz"),
            (b"/\xff\xfe", b"/\xff\xfe"),
            (b"", b""),
        ];
        for (field, want) in cases {
            assert_eq!(path(field).as_os_str().as_bytes(), want);
        }
    }

    #[test]
    fn a_device_that_can_be_pulled_out() {
        let scratch = crate::place::tests::Scratch::new("sys");
        let make = |name: &str, removable: &str| {
            let dir = scratch.path().join(name);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.parent().unwrap().join("removable"), removable).unwrap();
            dir
        };
        let disk = make("pci0/nvme0n1/nvme0n1p2", "0\n");
        let stick = make("pci0/usb3/3-1/block/sda/sda1", "0\n");
        let card = make("pci0/mmc0/mmcblk0/mmcblk0p1", "1\n");
        assert!(!is_removable(&disk, 0) && is_removable(&stick, 0) && is_removable(&card, 0));
        for (made_of, removable) in [(&disk, false), (&stick, true), (&card, true)] {
            let name = format!("virtual/dm-{}", made_of.file_name().unwrap().display());
            let joined = scratch.path().join(name);
            fs::create_dir_all(joined.join("slaves")).unwrap();
            std::os::unix::fs::symlink(made_of, joined.join("slaves/0")).unwrap();
            assert_eq!(is_removable(&joined, 0), removable, "{}", made_of.display());
        }
        let round = scratch.path().join("virtual/dm-round");
        fs::create_dir_all(round.join("slaves")).unwrap();
        std::os::unix::fs::symlink(&round, round.join("slaves/0")).unwrap();
        assert!(!is_removable(&round, 0));
        assert!(!is_removable(Path::new("/nothing"), 0));
    }

    #[test]
    fn the_desktops_folders_have_the_players_names() {
        let home = Path::new("/home/me");
        let text = b"# comment
XDG_DESKTOP_DIR=\"$HOME/Schreib\\\\tisch\"
 XDG_DOCUMENTS_DIR=\"/data/Dokumente\"
XDG_MUSIC_DIR=\"$HOME/Musik\"
";
        let want = [(Personal::Desktop, "/home/me/Schreib\\tisch"), (Personal::Documents, "/data/Dokumente")];
        assert_eq!(user_dirs(text, home), want.map(|(what, path)| (what, PathBuf::from(path))));
        for none in [
            "XDG_DESKTOP_DIR=\"$HOME/\"",
            "XDG_DESKTOP_DIR=\"$HOME\"",
            "XDG_DESKTOP_DIR=\"a\"",
            "XDG_DESKTOP_DIR=",
            "XDG_DESKTOP_DIR=\"",
            "XDG_DESKTOP_DIR=\"\\\"",
        ] {
            assert_eq!(user_dirs(none.as_bytes(), home), [], "{none}");
        }
    }

    #[test]
    fn this_computers_table_reads() {
        let here = here(&std::env::temp_dir()).expect("a mount");
        assert!(here.at.is_absolute() && !here.kind.is_empty());
        assert!(volume(&std::env::temp_dir()).unwrap().free > 0);
        assert!(volume(Path::new("/nothing/here")).is_err());
    }
}
