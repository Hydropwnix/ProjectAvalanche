fn main() {
    ssx_winres::version_data(&[ssx_winres::Program {
        bin: "avalanche-server",
        file: "avalanche-server.exe",
        description: "Project Avalanche dedicated server",
        icon: None,
    }]);
}
