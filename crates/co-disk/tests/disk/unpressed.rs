//! What a look lets go where no press asked for it.

use std::{
    fs::{
        self,
        File,
    },
    path::Path,
    time::{
        Duration,
        SystemTime,
    },
};

use co_core::{
    Clock as _,
    System,
    SystemClock,
};
use co_disk::{
    ByItself,
    Disk,
    DiskRules,
    Look,
    Unpressed,
    Users,
    UsersError,
};
use jiff::SignedDuration;
use toml::de::Error as TomlError;

use crate::Home;

const DAY: Duration = Duration::from_secs(24 * 3600);

/// The settings that let `kinds` go once nobody used them for a day.
fn by_itself(kinds: &str) -> Result<ByItself, TomlError> {
    toml::from_str(&format!(
        "below_gb = 50\nkinds = [{kinds}]\nunused = \"24h\""
    ))
}

impl Home {
    /// A look for a run without a press, two days from now, which lets `kinds` go but for what `closed` names.
    fn unpressed(&self, kinds: &str, closed: &dyn Fn(&Path) -> bool) -> Look {
        self.unpressed_beside(kinds, closed, &Ok(Users::default()))
    }

    /// The same beside `users`.
    fn unpressed_beside(
        &self,
        kinds: &str,
        closed: &dyn Fn(&Path) -> bool,
        users: &Result<Users, UsersError>,
    ) -> Look {
        let rules = by_itself(kinds).expect("the settings");
        let now = SystemClock.now() + SignedDuration::from_hours(48);
        let disk = Disk {
            rules: &self.rules,
            home: self.folder.path(),
            runner: &System::default(),
            unpressed: Some(Unpressed {
                rules: &rules,
                now,
                closed,
            }),
        };
        disk.look(now.into(), users).expect("a look")
    }

    /// Why the clone's build folder stays.
    fn kept(&self, closed: &dyn Fn(&Path) -> bool) -> String {
        let builds = self.unpressed(r#""builds""#, closed).kinds.swap_remove(0);
        assert_eq!(builds.goes, []);
        builds.stays[0].why.clone()
    }

    /// Dates the file `path` two days ahead, as if written a moment ago when the look runs.
    fn touch(&self, path: &str) {
        let file = File::options()
            .append(true)
            .open(self.path(path))
            .expect("the file");
        file.set_modified(SystemTime::now() + 2 * DAY)
            .expect("its time");
    }
}

/// Break: look at every kind, and what the settings do not name goes.
#[test]
fn a_kind_the_settings_do_not_name_is_not_looked_at() {
    let home = Home::new();
    let count = |kinds: &str| home.unpressed(kinds, &|_| false).kinds[0].goes.len();
    assert_eq!((count(r#""builds""#), count(r#""caches""#)), (1, 0));
}

/// Breaks: look at the folder's own time alone, or at its files and not at the clone's.
#[test]
fn a_build_folder_stays_while_somebody_builds_or_works_in_its_clone() {
    let home = Home::new();
    home.touch("work/ada/engine/target/debug/deps/engine.o");
    assert_eq!(home.kept(&|_| false), "it was written to lately");

    for file in ["index", "HEAD"] {
        let home = Home::new();
        home.touch(&format!("work/ada/engine/.git/{file}"));
        assert_eq!(
            home.kept(&|_| false),
            "somebody worked in its clone lately",
            "{file}"
        );
    }
}

/// Break: ask who uses a folder before its files are read: whoever starts in the clone meanwhile loses its packages.
#[test]
fn who_uses_a_folder_is_asked_after_its_files_are_read() {
    let home = Home::new();
    let why = |home: &Home| {
        let nobody_knows = Err(UsersError::NoFiles);
        let look = home.unpressed_beside(r#""builds""#, &|_| false, &nobody_knows);
        look.kinds[0].stays[0].why.clone()
    };
    assert!(why(&home).starts_with("we can't tell who uses it"));
    home.touch("work/ada/engine/target/debug/deps/engine.o");
    assert_eq!(why(&home), "it was written to lately");
}

/// Break: ask of the folder alone.
#[test]
fn a_build_folder_with_a_closed_file_stays() {
    let home = Home::new();
    let closed = fs::canonicalize(home.folder.path()).expect("the home");
    let closed = closed.join("work/ada/engine/target/debug/deps/engine.o");
    let is_closed = |path: &Path| fs::canonicalize(path).is_ok_and(|path| path == closed);
    assert_eq!(
        home.kept(&is_closed),
        "no member may delete all that is in it"
    );
}

/// Breaks: take Docker's images among the kinds, or a time that lets everything go.
#[test]
fn the_settings_take_no_image_and_no_time_of_nothing() {
    let images = by_itself(r#""builds", "images""#).expect_err("a refusal");
    assert!(images.to_string().contains("at a press alone"), "{images}");
    let rules = "repos = []\nclones = []\n[by_itself]\nbelow_gb = 50\nkinds = []\nunused = \"0s\"";
    let never = toml::from_str::<DiskRules>(rules).expect_err("a refusal");
    assert!(never.to_string().contains("above 0"), "{never}");
    assert_eq!(
        by_itself(r#""builds""#).expect("the settings").below(),
        50_000_000_000
    );
}
