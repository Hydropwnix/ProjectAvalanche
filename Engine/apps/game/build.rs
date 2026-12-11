include!("../../assets/branding/exe_icon.rs");

fn main() -> std::io::Result<()> {
    // the game's icon: the ice triangle in red (the launcher's is blue)
    embed_exe_icon(std::path::Path::new("../../assets/branding/game-icon.ico"))
}
