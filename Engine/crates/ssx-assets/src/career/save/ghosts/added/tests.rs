use super::*;

fn id(s: &str) -> ContentId {
    s.parse().unwrap()
}

fn ghost(n: u8) -> Vec<u8> {
    vec![n; 40]
}

#[test]
fn keep_takes_a_slot_once_and_reads_back() {
    let (a, b) = (id("pkg:event/a"), id("pkg:event/b"));
    let mut g = AddedGhosts::default();
    assert_eq!(g.keep(&a, 61_000, ghost(1)).unwrap(), Some(0));
    assert_eq!(g.keep(&b, 5_000, ghost(2)).unwrap(), Some(1));
    assert_eq!(g.keep(&a, 62_000, ghost(3)).unwrap(), Some(0), "a new best keeps its slot");
    assert_eq!(g.own_slot(&a, 62_000), Some(0));
    assert_eq!(g.own_slot(&a, 61_000), None, "the row's score is not the profile's best");
    let back = AddedGhosts::parse(&g.write()).unwrap();
    assert_eq!(back, g);
    assert_eq!(back.container(&a, 0), Some(&ghost(3)[..]));
    assert_eq!(back.container(&a, 1), None);
    let c = id("pkg:event/c");
    assert_eq!(g.keep_in_memory(&a, 70_000).unwrap(), Some(0));
    assert_eq!(g.keep_in_memory(&c, 1).unwrap(), None);
    assert_eq!(AddedGhosts::parse(&g.write()).unwrap().row(&c).map(|r| r.slot), Some(None));
    assert!(g.keep(&a, 1, Vec::new()).is_err());
    assert!(g.keep(&a, 1, vec![0; MAX_SLOT_CONTAINER + 1]).is_err());
}

#[test]
fn a_full_table_keeps_the_best_without_a_ghost() {
    let mut g = AddedGhosts::default();
    for i in 0..SLOTS {
        assert_eq!(g.keep(&id(&format!("pkg:event/e{i}")), 1, ghost(1)).unwrap(), Some(i));
    }
    let late = id("pkg:event/late");
    assert_eq!(g.keep(&late, 9, ghost(2)).unwrap(), None, "every slot holds another event's ghost");
    assert_eq!(g.own_slot(&late, 9), None);
    let back = AddedGhosts::parse(&g.write()).unwrap();
    assert_eq!(back.row(&late).map(|r| (r.score, r.slot)), Some((9, None)));
    let mut g = AddedGhosts::default();
    for i in 0..MAX_ROWS {
        g.keep_in_memory(&id(&format!("pkg:event/e{i}")), 1).unwrap();
    }
    assert!(g.keep(&id("pkg:event/over"), 9, ghost(2)).is_err(), "no row left");
    assert_eq!(g.keep(&id("pkg:event/e0"), 9, ghost(2)).unwrap(), Some(0), "a row of its own");
    assert!(g.write().len() <= MAX_FILE_LEN);
}

#[test]
fn a_damaged_file_is_refused_row_by_row_or_whole() {
    let mut g = AddedGhosts::default();
    g.keep(&id("pkg:event/a"), 1, ghost(1)).unwrap();
    g.keep(&id("pkg:event/b"), 2, ghost(2)).unwrap();
    let good = g.write();
    let mut bad = good.clone();
    let at = HEADER + 2 + "pkg:event/a".len() + 10 + 5;
    bad[at] ^= 0x40;
    let read = AddedGhosts::parse(&bad).unwrap();
    assert_eq!(read.len(), 1);
    assert!(read.refused().next().unwrap().contains("CRC"), "{:?}", read.refused().collect::<Vec<_>>());
    let again = read.write();
    assert_eq!(again.len(), bad.len(), "the write holds what the file held");
    let back = AddedGhosts::parse(&again).unwrap();
    assert_eq!(back.rows, read.rows);
    assert_eq!(
        back.refused.iter().map(|(b, _)| b).collect::<Vec<_>>(),
        read.refused.iter().map(|(b, _)| b).collect::<Vec<_>>()
    );
    let mut r = read.clone();
    assert_eq!(r.keep(&id("pkg:event/c"), 3, ghost(3)).unwrap(), Some(2));
    for bad_id in ["ssx:event/a", "pkg:drop/a"] {
        let mut h = AddedGhosts::default();
        h.rows.insert(id(bad_id), AddedRow { score: 1, slot: Some(0), container: ghost(1) });
        let read = AddedGhosts::parse(&h.write()).unwrap();
        assert!(read.is_empty() && read.refused().count() == 1, "{bad_id}");
    }
    assert!(AddedGhosts::parse(&good[..good.len() - 1]).is_err());
    let mut longer = good.clone();
    longer.push(0);
    assert!(AddedGhosts::parse(&longer).is_err());
    let mut count = good.clone();
    count[12..16].copy_from_slice(&((MAX_ROWS + 1) as u32).to_le_bytes());
    assert!(AddedGhosts::parse(&count).unwrap_err().to_string().contains("rows"));
    let mut big = good.clone();
    let n = HEADER + 2 + "pkg:event/a".len() + 6;
    big[n..n + 4].copy_from_slice(&((MAX_SLOT_CONTAINER + 1) as u32).to_le_bytes());
    assert!(AddedGhosts::parse(&big).is_err());
    let mut magic = good.clone();
    magic[0] = b'X';
    assert!(AddedGhosts::parse(&magic).is_err());
    assert!(AddedGhosts::parse(&vec![0; MAX_FILE_LEN + 1]).unwrap_err().to_string().contains("longer"));
}

#[test]
fn the_file_is_beside_the_saves_state() {
    assert_eq!(ghosts_path(Path::new("/p/ssxvprofile")), Path::new("/p/ssxvprofile.mods.ghosts"));
    assert_eq!(ghosts_path(Path::new("x.sav")), Path::new("x.sav.mods.ghosts"));
}
