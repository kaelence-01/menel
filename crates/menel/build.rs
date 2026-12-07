//! Embeds the application icon in `menel.exe` (ADR-0011). `embed-resource` does nothing for
//! non-Windows targets and uses MinGW's `windres` when cross-building from Linux.

use embed_resource::CompilationResult;

fn main() {
    println!("cargo:rerun-if-changed=menel.rc");
    println!("cargo:rerun-if-changed=assets/menel.ico");
    match embed_resource::compile("menel.rc", embed_resource::NONE) {
        CompilationResult::NotAttempted(why) => {
            println!("cargo:warning=menel.exe is built without its icon: {why}");
        }
        CompilationResult::Failed(e) => panic!("embedding the icon in menel.exe failed: {e}"),
        CompilationResult::NotWindows | CompilationResult::Ok => {}
    }
}
