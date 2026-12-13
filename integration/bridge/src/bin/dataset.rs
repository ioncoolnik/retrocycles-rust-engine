use retrocycles_arena_bridge::dataset::cli::{
    DatasetCommand, HELP, command_help, execute_command, parse_args,
};
use std::io::ErrorKind;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args = std::env::args_os()
        .skip(1)
        .map(|arg| arg.into_string())
        .collect::<Result<Vec<_>, _>>();
    let Ok(args) = args else {
        eprintln!("dataset: arguments must be valid Unicode");
        return ExitCode::from(2);
    };
    let names: Vec<_> = args.iter().map(String::as_str).collect();
    match names.as_slice() {
        ["--help" | "-h" | "help"] => {
            println!("{HELP}");
            return ExitCode::SUCCESS;
        }
        ["help", command] | [command, "--help" | "-h"] => {
            if let Some(help) = command_help(command) {
                println!("{help}");
                return ExitCode::SUCCESS;
            }
        }
        _ => {}
    }
    let command = match parse_args(&args) {
        Ok(command) => command,
        Err(error) => {
            eprintln!("dataset: {error}\nRun dataset --help for usage.");
            return ExitCode::from(2);
        }
    };
    match execute_command(&command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("dataset: {error}");
            let validation_failure =
                matches!(
                    command,
                    DatasetCommand::Validate { .. } | DatasetCommand::ValidateJson { .. }
                ) && matches!(error.kind(), ErrorKind::InvalidData | ErrorKind::NotFound);
            ExitCode::from(if validation_failure { 1 } else { 2 })
        }
    }
}
