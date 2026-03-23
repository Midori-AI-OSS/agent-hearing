use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;

#[pyfunction]
fn run_command(command: &str, args: Vec<String>) -> PyResult<(i32, String, String)> {
    let output = match command {
        "init" => bloom_hearing_init::run_cli(&args),
        "transcribe" => bloom_hearing_transcribe::run_cli(&args),
        "review" => bloom_hearing_review::run_cli(&args),
        "qa" => bloom_hearing_qa::run_cli(&args),
        "voice-map" => bloom_hearing_voice_map::run_cli(&args),
        "manage-voice" => bloom_hearing_manage_voice::run_cli(&args),
        _ => {
            return Err(PyValueError::new_err(format!(
                "unsupported command `{command}`"
            )));
        }
    };
    Ok((output.exit_code, output.stdout, output.stderr))
}

#[pyfunction]
fn commands() -> Vec<String> {
    vec![
        "init".to_string(),
        "transcribe".to_string(),
        "review".to_string(),
        "qa".to_string(),
        "voice-map".to_string(),
        "manage-voice".to_string(),
    ]
}

#[pymodule]
fn _native(module: &Bound<'_, PyModule>) -> PyResult<()> {
    module.add_function(wrap_pyfunction!(run_command, module)?)?;
    module.add_function(wrap_pyfunction!(commands, module)?)?;
    Ok(())
}
