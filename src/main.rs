#![forbid(unsafe_code)]

fn main() {
    ghox::ui::enable_ansi();
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let code = ghox::commands::execute(args);
    ghox::commands::exit(code);
}
