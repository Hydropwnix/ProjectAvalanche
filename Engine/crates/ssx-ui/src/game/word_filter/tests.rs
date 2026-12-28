use super::*;

fn kept(line: &str) {
    assert_eq!(mask(line), line);
}

fn listed(list: &str) -> Vec<(String, bool)> {
    let lines = list.lines().filter(|l| !l.is_empty() && !l.starts_with('#'));
    lines
        .flat_map(|l| l.split([':', ',']))
        .map(|w| (w.trim().replace('*', ""), w.trim().starts_with('*')))
        .filter(|(w, _)| !w.is_empty())
        .collect()
}

#[test]
fn every_listed_form_is_masked_in_a_sentence_and_every_allowed_one_is_not() {
    for list in LISTS {
        assert!(listed(list).len() > 20, "a list is short");
        for (word, open) in listed(list) {
            let stars = "*".repeat(word.chars().count());
            assert_eq!(mask(&word), stars, "{word}");
            assert_eq!(mask(&word.to_uppercase()).chars().filter(|&c| c != '*').count(), 0, "{word}");
            assert_eq!(mask(&format!("1st run, {word}! ok")), format!("1st run, {stars}! ok"));
            if open {
                assert_eq!(mask(&format!("so un{word}ed ok")), format!("so **{stars}** ok"));
            }
        }
    }
    let allowed = listed(ALLOWED);
    assert!(allowed.len() > 90);
    for (word, _) in allowed {
        for line in [word.clone(), word.to_uppercase(), format!("well, {word}. ok")] {
            kept(&line);
        }
    }
}

#[test]
fn an_allowed_word_covers_itself_alone() {
    assert_eq!(mask("snigger nigger sniggering"), "snigger ****** sniggering");
    assert_eq!(mask("pussy cat, pussy"), "pussy cat, *****");
    assert_eq!(mask("die Pute, sale pute"), "die Pute, sale ****");
}

#[test]
fn compatibility_forms_case_and_accents_fold() {
    for (line, shown) in [
        ("\u{FF26}\u{FF35}\u{FF23}\u{FF2B} it", "**** it"),
        ("FuCk it", "**** it"),
        ("f\u{FC}ck f\u{FA}ck fu\u{301}ck", "**** **** *****"),
        ("encule ENCUL\u{C9} encule\u{301}", "****** ****** *******"),
        ("negre n\u{E8}gre", "***** *****"),
        ("so wichst man", "so ****** man"),
        ("fu\u{200B}c\u{AD}k", "******"),
        ("\u{FF8F}\u{FF9D}\u{FF7A}", "***"),
    ] {
        assert_eq!(mask(line), shown, "{line}");
    }
    assert_eq!(mask("Möse"), "****");
    kept("Mose cono");
}

#[test]
fn digits_and_signs_stand_for_letters() {
    for (line, shown) in [
        ("n1gger n!gger", "****** ******"),
        ("a$$hole @sshole a55h0le", "******* ******* *******"),
        ("wh0re b1tch 5lut tw4t", "***** ***** **** ****"),
        ("c0ck5ucker f@gg0t", "********** ******"),
        ("fuck1 2fuck fuck! fuck5", "***** 2**** ****! *****"),
    ] {
        assert_eq!(mask(line), shown, "{line}");
    }
    for line in
        ["5000 m in 1:30.55", "it costs 5$ or 70 $", "1080 to 540!", "455 5107 7747", "lap 3 of 4", "wow! no way!"]
    {
        kept(line);
    }
}

#[test]
fn repeated_letters_and_separators_do_not_hide_a_word() {
    for (line, shown) in [
        ("fuuuuck fffuckkk", "******* ********"),
        ("niiiggggerrr", "************"),
        ("f.u.c.k you", "******* you"),
        ("f u c k you", "******* you"),
        ("f - u - c - k", "*************"),
        ("oh s-l-u-t ok", "oh ******* ok"),
        ("f_u_c_k, fu.ck, f*u*c*k", "*******, *****, *******"),
        ("ff uu cc kk", "***********"),
        ("5.l.u.t", "*******"),
        ("you.fu.ck", "you.*****"),
        ("fils-de-pute filsdepute fils  de  pute", "************ ********** **************"),
    ] {
        assert_eq!(mask(line), shown, "{line}");
    }
    kept("Niger niger Niiger");
    for line in ["mio dio. cane!", "as shole", "the slu they", "I saw hor es", "a f u n k run"] {
        kept(line);
    }
}

#[test]
fn ordinary_sentences_stay() {
    for line in [
        "Nice class, the assassin from Scunthorpe passed the grass in Sussex",
        "who're you? they're off, it's Essex' best",
        "Dickens had a cocktail at the cockpit; what a therapist, an analysis of the bass!",
        "shit, that was a damn good tweak, crap landing though, what the hell",
        "take a bite, the snow is thick. Dick is late, he pushes the button",
        "raccoon and tycoon in a cocoon, fickle weather, no regrets",
        "he raced in an essex shirt; it was hit and miss",
        "Der Schnee ist dick, das war Scheiße, aber die Strecke ist geil",
        "Ich habe die Prüfung in Montenegro bestanden, Schwarzenegger auch",
        "Wer fährt als Nächstes? Die Hürde war hoch, heute hupen alle",
        "Der Fisch wog 3 Kilo, die Kleidung ist saloppe Mode, Muckefuck statt Kaffee",
        "Das nutzt nichts, die Nüsse und die Mütze sind weg",
        "je suis en retard, tu descends avec ton chat ou ta chatte ?",
        "Le député a une bonne réputation, on se dispute la première place",
        "merde, c'est con, putain la bite d'amarrage, quelle chute !",
        "le cheval de Troie, la guerre de Troie, un pull d'agneau",
        "salopette de ski, un calcul, la culotte et le cul-de-sac",
        "Che bella pista, cazzo! Il finocchio è una verdura, merda",
        "La guerra di Troia e il cavallo di Troia, la fermata del bus",
        "il putto dell'altare, d'agosto, l'ago nel pagliaio, d'ago",
        "Mamma mia, che figata, domani scopriamo un'altra discesa",
        "¡Vamos con todo! El cono negro está en la montaña, coño, qué mierda de nieve",
        "Tengo quince años y una buena reputación, la computadora disputa la carrera",
        "la zorra y la polla cruzan el sexto camino, hola Kike",
        "パチンコに行く、ワンマンコンサートも見たい",
        "ファックスを送る。荷物がビッチリ入っている",
        "このコースは楽しいね、うまく滑れた、くそ",
        "スノーマンコースで勝った、がまんこそ大事",
    ] {
        kept(line);
    }
}

#[test]
fn japanese_words_are_found_without_spaces() {
    for (line, shown) in [
        ("おまえのまんこだ", "おまえの***だ"),
        ("このビッチが", "この***が"),
        ("ファック!", "****!"),
        ("マザー・ファッカーめ", "*********め"),
        ("マ.ン.コ", "*****"),
        ("fuckだ", "****だ"),
    ] {
        assert_eq!(mask(line), shown, "{line}");
    }
}

struct Numbers(u64);

impl Numbers {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

#[test]
fn hostile_text_keeps_its_length_and_every_unmasked_character() {
    let mut n = Numbers(0x9E37_79B9_7F4A_7C15);
    let hostile: Vec<char> = "fuckniger$@!105. -*\u{301}\u{308}\u{303}\u{200B}\u{202E}\u{3099}\u{309A}\u{FB03}\u{FDFA}\
                              \u{130}\u{1E9E}ßœÆまんコンーファック・死\u{AC01}\u{1F595}\u{10FFFF}\0\n"
        .chars()
        .collect();
    let words: Vec<String> = LISTS.iter().chain([&ALLOWED]).flat_map(|l| listed(l)).map(|w| w.0).collect();
    let mut masked = 0;
    for round in 0..20_000 {
        let mut line = String::new();
        for _ in 0..n.below(60) {
            match (round + n.below(3)) % 4 {
                0 => line.push(hostile[n.below(hostile.len())]),
                1 => line.extend(char::from_u32(n.below(0x11_0000) as u32)),
                2 => line.push_str(&words[n.below(words.len())]),
                _ => line.push([' ', '.', 'a'][n.below(3)]),
            }
        }
        let shown = mask(&line);
        assert_eq!(shown.chars().count(), line.chars().count(), "{line:?}");
        assert!(line.chars().zip(shown.chars()).all(|(a, b)| a == b || b == MASK), "{line:?}");
        assert_eq!(mask(&shown).chars().count(), shown.chars().count());
        masked += usize::from(shown != line);
    }
    assert!(masked > 2_500, "{masked} lines masked");
}

#[test]
fn the_cost_grows_with_the_length_alone() {
    let filter = Filter::new(&LISTS, ALLOWED).expect("the lists build");
    for unit in
        ["fuck", "f.u.c.k.", "nigger ", "snigger ", "a", "5", "$!", "\u{FDFA}", "f u ", "まんこ", "ni", "\u{301}"]
    {
        let line = |chars: usize| unit.chars().cycle().take(chars).collect::<String>();
        let time = |text: &str| {
            let one = |_| {
                let start = std::time::Instant::now();
                std::hint::black_box(filter.mask(std::hint::black_box(text)));
                start.elapsed()
            };
            (0..7).map(one).min().unwrap_or_default().as_secs_f64()
        };
        let (short, long) = (time(&line(4096)), time(&line(65_536)));
        assert!(long < short * 80.0, "{unit:?}: {short} s for 4096 characters, {long} s for 65536");
    }
}

#[test]
fn a_broken_list_is_an_error() {
    for list in ["a", "ok: b", "x.y", "* *", ":"] {
        assert!(Filter::new(&[list], "").is_err(), "{list:?}");
    }
    let empty = Filter::new(&["# nothing"], "").expect("an empty list builds");
    assert_eq!(empty.mask("fuck"), "fuck");
}
