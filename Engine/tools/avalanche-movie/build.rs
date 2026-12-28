//! The version data of `avalanche-movie.exe` (`ssx_winres`).

fn main() {
    ssx_winres::version_data(&[ssx_winres::Program {
        bin: "avalanche-movie",
        file: "avalanche-movie.exe",
        description: "Project Avalanche movie decoder",
        icon: None,
    }]);
}
