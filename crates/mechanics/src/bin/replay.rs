use std::process::ExitCode;

fn main() -> ExitCode {
    let Some(name) = std::env::args().nth(1) else {
        eprintln!("usage: replay SAVE_NAME");
        return ExitCode::FAILURE;
    };
    match mechanics::game::Game::load(&name) {
        Ok(game) => {
            println!("OK: {} ticks verified, final hash {:016x}", game.play().tick(), game.play().state_hash());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("replay: {e}");
            ExitCode::FAILURE
        }
    }
}
