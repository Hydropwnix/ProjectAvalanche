use super::*;
use crate::data_folder::tests::{Scratch, unpack};

#[test]
fn a_located_folder_has_whole_game_data() {
    let s = Scratch::new("locate");
    unpack(&s, "Spiele/GameData");
    assert_eq!(locate(&s.at("Spiele")), Ok(s.at("Spiele/GameData")));
    assert_eq!(locate(&s.at("Spiele/GameData")), Ok(s.at("Spiele/GameData")));
    std::fs::write(s.at("Spiele/GameData/big/cache1/c.bin"), "shorter").unwrap();
    assert!(locate(&s.at("Spiele")).unwrap_err().contains("no game data"));
    assert!(locate(&s.at("nothing")).is_err());
}

#[test]
fn a_setup_asks_for_what_is_missing() {
    let s = Scratch::new("asked");
    let player = s.at("app");
    let asked = asked_for_setup(&s.at("app/GameData"), &player).unwrap();
    assert_eq!((asked.bytes, asked.largest_file, asked.longest_path), (DISC_BYTES, LARGEST_FILE, LONGEST_PATH));
    unpack(&s, "app/GameData");
    let asked = asked_for_setup(&s.at("app/GameData"), &player).unwrap();
    assert_eq!(asked.bytes, DISC_BYTES - bytes_below(&s.at("app/GameData")), "what is there counts");
    let place = judge_for_setup(&s.at("app"), &player).unwrap();
    assert_eq!(place.folder, s.at("app/GameData"), "the player's folder: the game data's own folder in it");
    assert!(matches!(judge_for_setup(&s.at("app/Profiles"), &player), Err(Refusal::InsidePlayerFolder(_))));
}
