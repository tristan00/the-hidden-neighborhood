use std::process::ExitCode;

fn main() -> ExitCode {
    let port = std::env::args().nth(1).map_or(Ok(mechanics::api::DEFAULT_PORT), |p| p.parse());
    let requests = match port.map_err(|e| e.to_string()).and_then(|p| mechanics::api::listen(p).map(|rx| (p, rx)).map_err(|e| e.to_string())) {
        Ok((port, rx)) => {
            println!("urban_life api listening on 127.0.0.1:{port}");
            rx
        }
        Err(e) => {
            eprintln!("serve: {e}");
            return ExitCode::FAILURE;
        }
    };
    let mut game = None;
    for (line, reply) in requests {
        let _ = reply.send(mechanics::api::handle(&mut game, &line));
    }
    ExitCode::SUCCESS
}
