use super::*;
use vergence_fuzz::{Rng, iters, mutate_once, trying};

const FIREFOX: &str = "\"url\",\"username\",\"password\",\"httpRealm\",\"formActionOrigin\",\"guid\",\"timeCreated\",\"timeLastUsed\",\"timePasswordChanged\"\r
\"https://www.shop.example\",\"pat\",\"a \"\"quoted\"\", one\",,\"https://www.shop.example\",\"{1}\",\"1\",\"2\",\"3\"\r
\"http://shop.example\",\"pat\",\"a \"\"quoted\"\", one\",,\"\",\"{2}\",\"1\",\"2\",\"3\"\r
\"https://shop.example\",\"pat\",\"an older one\",,\"\",\"{3}\",\"1\",\"2\",\"3\"\r
\"https://router.example:8443\",\"\",\" spaces \",\"The router\",,\"{4}\",\"1\",\"2\",\"3\"\r
\"chrome://FirefoxAccounts\",\"id\",\"{\"\"version\"\":1}\",\"Firefox Accounts credentials\",,\"{5}\",\"1\",\"2\",\"3\"\r
\"https://empty.example\",\"\",\"\",,,\"{6}\",\"1\",\"2\",\"3\"\r
";

fn set(t: &str) -> Edit {
    Edit::Set(Wiping(t.into()))
}

fn names(f: &Found) -> Vec<&str> {
    f.entries.iter().map(|p| p.name.as_str()).collect()
}

fn words(f: &Found) -> Vec<&str> {
    f.left.iter().map(|l| l.words.as_str()).collect()
}

#[test]
fn what_firefox_writes() {
    let f = parse(FIREFOX.as_bytes()).unwrap();
    assert_eq!(f.program, Some("Firefox"));
    assert_eq!(names(&f), ["shop.example", "shop.example (2)", "router.example:8443"]);
    let [a, b, c] = &f.entries[..] else { panic!() };
    assert_eq!((a.place.as_str(), a.user.as_str(), a.kind), ("https://www.shop.example", "pat", kind::WEB));
    assert_eq!((&a.password, &a.note), (&set("a \"quoted\", one"), &Edit::Keep));
    assert_eq!(b.password, set("an older one"), "two passwords for one site: both are kept");
    assert_eq!((&c.password, &c.note), (&set(" spaces "), &set("httpRealm: The router")));
    assert_eq!(words(&f), ["1 has no password", "1 is in the file twice", "1 is the browser's own"]);
    assert!(f.left[1..].iter().all(|l| !l.only_there), "nothing is lost with the file");
    // The order the other way: the address with https is the one that stays.
    let two = "url,username,password\nhttp://a.example,p,x\nhttps://www.a.example/,p,x";
    let f = parse(two.as_bytes()).unwrap();
    assert_eq!((f.entries.len(), f.entries[0].place.as_str()), (1, "https://www.a.example/"));
}

/// Nothing of a file is lost without a word.
#[test]
fn what_is_not_quite_the_same() {
    let t = "name,url,username,password\nRouter,ssh://box.example,root,pw\nAdmin,https://box.example/admin,root,pw\n\
             Admin,https://box.example/other,root,pw\nadmin,https://box.example,root,new\n";
    let f = parse(t.as_bytes()).unwrap();
    assert_eq!(names(&f), ["Router", "Admin", "Admin (2)", "admin (3)"]);
    assert!(f.left.is_empty());
    // Two columns for one thing.
    let t = "title,name,url,website,username,password,password\n\
             A,B,https://a.example,https://b.example,u,one,two\nA,A,https://a.example,,u,one,one\n";
    let f = parse(t.as_bytes()).unwrap();
    assert_eq!(f.entries[0].note, set("name: B\nwebsite: https://b.example\npassword: two"));
    assert_eq!(f.entries[1].note, Edit::Keep);
    // A row with a code alone, one with a field alone, an address alone, nothing.
    let t = "Title,Url,Username,Password,OTPAuth,Tags,Notes\nCode,,,,otpauth://x,,\nTag,,,,,home,\nBare,b.example,,,,,\n,,,,,,\n";
    let f = parse(t.as_bytes()).unwrap();
    assert_eq!(names(&f), ["Code", "Tag"]);
    assert_eq!(words(&f), ["1 one-time code", "1 has no password", "1 row holds nothing"]);
    assert!(f.left[0].only_there && f.left[1].only_there && f.left[1].detail.starts_with("Bare."));
}

#[test]
fn a_password_in_an_address_is_not_shown() {
    for (place, is) in [
        ("https://bob:hunter2@router.example/a@b", "https://bob:•••@router.example/a@b"),
        ("https://a:b@c@d.example", "https://a:•••@d.example"),
        ("https://bob@router.example:8443", "https://bob@router.example:8443"),
        ("https://router.example:8443/x:y@z", "https://router.example:8443/x:y@z"),
        ("router", "router"),
    ] {
        assert_eq!(shown(place), is);
    }
}

#[test]
fn what_the_others_write() {
    let one = |t: &str| {
        let mut f = parse(t.as_bytes()).unwrap();
        (f.program.unwrap(), f.entries.remove(0), f)
    };
    let (by, p, _) = one("name,url,username,password,note\nShop,https://shop.example/,pat,pw,\"two\nlines\"\n");
    assert_eq!((by, p.name.as_str(), &p.note), ("Chrome, or a browser made from it", "Shop", &set("two\nlines")));
    let (by, p, f) =
        one("Title,URL,Username,Password,Notes,OTPAuth\nShop,https://shop.example/,pat,pw,,otpauth://x?secret=ABC\n");
    assert_eq!((by, &p.note), ("Safari", &Edit::Keep), "a code's secret is in no note");
    assert_eq!(words(&f), ["1 one-time code"]);
    let (by, p, f) =
        one("folder,favorite,type,name,notes,fields,reprompt,login_uri,login_username,login_password,login_totp\n\
         Work,1,login,Shop,Mine,\"PIN: 1234\",0,\"https://a.example,https://b.example\",pat,pw,\n\
         ,,note,Wi-Fi,the words,,0,,,,\n,,card,Bank,,,0,,,,\n");
    assert_eq!((by, p.place.as_str()), ("Bitwarden", "https://a.example"));
    assert_eq!(p.note, set("Mine\nAlso: https://b.example\nfolder: Work\nfields: PIN: 1234"));
    assert_eq!((names(&f), f.entries[0].kind), (vec!["Wi-Fi"], kind::NOTE));
    assert_eq!((words(&f), f.left[0].detail.starts_with("Bank.")), (vec!["1 is not a password"], true));
    let (by, p, _) = one(
        "Title,Url,Username,Password,OTPAuth,Favorite,Archived,Tags,Notes\nShop,https://a.example,p,w,,false,false,home,n\n",
    );
    assert_eq!((by, &p.note), ("1Password", &set("n\nTags: home")));
    let (by, p, _) = one(
        "\"Group\",\"Title\",\"Username\",\"Password\",\"URL\",\"Notes\",\"TOTP\",\"Icon\",\"Last Modified\",\"Created\"\n\
         \"Root\",\"Server\",\"pat\",\"pw\",\"ssh://server.example\",\"\",\"\",\"0\",\"2026\",\"2026\"\n",
    );
    assert_eq!((by, p.kind, &p.note), ("KeePassXC", kind::MACHINE, &set("Group: Root")));
}

#[test]
fn what_does_not_fit_is_named() {
    let head = "name,url,username,password,note\n";
    let long = "x".repeat(NOTE_MOST + 1);
    let name = &long[..NAME_MOST + 9];
    let t = format!(
        "{head}a,,,{},\nb,,,p,{long}\nc,,\"u\nv\",p,\nd,https://{long}.example,u,p,\ne,only,three\n{name},,,p,\nf,,,p,\n",
        &long[..PASSWORD_MOST + 1]
    );
    let f = parse(t.as_bytes()).unwrap();
    assert_eq!(f.entries.len(), 2);
    assert_eq!((f.entries[0].name.len(), names(&f)[1]), (NAME_MOST, "f"), "a name is only a name: it is cut");
    assert_eq!(f.entries[0].note, set(&format!("Name: {name}")), "and all of it is in the note");
    assert_eq!(words(&f), ["4 do not fit", "1 row is damaged"]);
    assert!(f.left[0].detail.starts_with("a, b, c, d.") && f.left[1].detail.starts_with("line 7."), "{f:?}");
    let many = format!("{head}{}", (0..=IMPORT_MOST).map(|i| format!("n{i},,u,p,\n")).collect::<String>());
    assert!(parse(many.as_bytes()).unwrap_err().contains("more than 10000"));
}

#[test]
fn what_is_no_such_file() {
    for t in
        ["", "\n\n", "a letter", "name,phone\nPat,1", "password\nx", "{\"items\": []}", "url,password\0\n", "\u{1}"]
    {
        assert_eq!(parse(t.as_bytes()).unwrap_err(), NOT_ONE, "{t:?}");
    }
    assert_eq!(parse(b"url,password\n\xff\xfe,x").unwrap_err(), NOT_ONE);
    for t in ["url,password\na,\"open", "url,password\n\"a\"b,c\n"] {
        assert!(parse(t.as_bytes()).unwrap_err().contains("in line 2 do not end"), "{t:?}");
    }
    // Other encodings, with their marks.
    let t = "url,username,password\r\nhttps://a.example,émile,pä\r\n";
    let wide =
        |of: fn(u16) -> [u8; 2]| "\u{feff}".encode_utf16().chain(t.encode_utf16()).flat_map(of).collect::<Vec<u8>>();
    for bytes in [t.into(), format!("\u{feff}{t}").into_bytes(), wide(u16::to_le_bytes), wide(u16::to_be_bytes)] {
        let f = parse(&bytes).unwrap();
        assert_eq!((f.entries[0].user.as_str(), &f.entries[0].password), ("émile", &set("pä")));
    }
}

#[test]
fn what_is_here_already() {
    let e = |name: &str, place: &str, user: &str| Entry {
        name: name.into(),
        place: place.into(),
        user: user.into(),
        ..Entry::default()
    };
    let list =
        [e("My shop", "https://SHOP.example/login", "pat"), e("Wi-Fi", "", ""), e("bare", "bank.example", "pat")];
    let t = "name,url,username,password\n1,http://www.shop.example,pat,x\n2,https://shop.example,sam,x\nwi-fi,,,x\n\
             3,https://bank.example,pat,x\n4,https://shop.example:8080,pat,x\n";
    let f = parse(t.as_bytes()).unwrap();
    assert_eq!(here(&f.entries, &list), [true, false, true, true, false]);
    assert_eq!(beside(&f.entries[0]).name, "1 (imported)");
    let long = Put { name: "é".repeat(NAME_MOST / 2), ..Put::default() };
    let name = beside(&long).name;
    assert!(name.len() <= NAME_MOST && name.ends_with("é (imported)"));
}

/// Whatever is in it: no panic, and nothing that the service would not take.
#[test]
fn any_file_at_all() {
    let mut rng = Rng::new(0x6373_7621);
    for i in 0..iters(3000) {
        let mut data = FIREFOX.as_bytes().to_vec();
        for _ in 0..=rng.below(6) {
            mutate_once(&mut rng, &mut data);
        }
        trying("any_file_at_all", &data);
        let Ok(f) = parse(&data) else { continue };
        for p in f.entries {
            let of = i as u32 + 1;
            let m = vergence_dm::keys::window::ToService::Import { n: 0, of, put: p };
            let bytes = m.to_bytes(1);
            assert_eq!(vergence_dm::keys::window::ToService::parse(&bytes[5..]).unwrap().1, m);
        }
    }
}

#[test]
fn only_the_file_that_was_read_is_deleted() {
    let dir = std::env::temp_dir().join(format!("vergence-passwords-import-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir(&dir).unwrap();
    let at = dir.join("passwords.csv");
    fs::write(&at, FIREFOX).unwrap();
    let (source, f) = read(&at).unwrap();
    assert_eq!((source.name().as_str(), f.entries.len()), ("passwords.csv", 3));
    // Another one under its name, a longer one, a link to it.
    fs::rename(&at, dir.join("away")).unwrap();
    fs::write(&at, FIREFOX).unwrap();
    assert!(source.delete().is_err() && at.exists());
    fs::remove_file(&at).unwrap();
    std::os::unix::fs::symlink(dir.join("away"), &at).unwrap();
    assert!(source.delete().is_err() && dir.join("away").exists());
    assert_eq!(read(&at).unwrap().0.name(), "away", "through a link: the file itself");
    fs::remove_file(&at).unwrap();
    fs::rename(dir.join("away"), &at).unwrap();
    source.delete().unwrap();
    assert!(!at.exists() && source.delete().is_err());
    assert!(read(&dir).unwrap_err().contains("not a file") && read(&at).is_err());
    fs::remove_dir_all(&dir).unwrap();
}

/// What the service writes for an export (vergence-keys, tests/service.rs).
#[test]
fn our_own_export_comes_back() {
    let f = parse(
        b"folder,favorite,type,name,notes,fields,reprompt,login_uri,login_username,login_password,login_totp\r\n\
          ,,login,\"Example Shop\",,,0,\"https://shop.example\",\"someone\",\"=a \"\"secret\"\",\",\r\n\
          ,,note,\" =Wi-Fi\",\"one\n two\",,0,,,,\r\n",
    )
    .unwrap();
    assert!(f.left.is_empty(), "{:?}", f.left);
    let [shop, wifi] = &f.entries[..] else { panic!() };
    let set = |t: &str| Edit::Set(Wiping(t.into()));
    assert_eq!((shop.kind, shop.name.as_str(), shop.user.as_str()), (kind::WEB, "Example Shop", "someone"));
    assert_eq!((&shop.password, shop.place.as_str()), (&set("=a \"secret\","), "https://shop.example"));
    assert_eq!((wifi.kind, wifi.name.as_str(), &wifi.note), (kind::NOTE, "=Wi-Fi", &set("one\n two")));
}
