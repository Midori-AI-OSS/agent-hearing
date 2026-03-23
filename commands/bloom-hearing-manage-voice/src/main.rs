use bloom_hearing_manage_voice::run_cli;

fn main() {
    let arguments = std::env::args().skip(1).collect::<Vec<_>>();
    let output = run_cli(&arguments);
    if !output.stdout.is_empty() {
        print!("{}", output.stdout);
    }
    if !output.stderr.is_empty() {
        eprint!("{}", output.stderr);
    }
    std::process::exit(output.exit_code);
}
