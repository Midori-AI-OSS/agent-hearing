use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;

#[pyfunction]
fn run_command(
    py: Python<'_>,
    command: &str,
    args: Vec<String>,
) -> PyResult<(i32, String, String)> {
    let sys = py.import("sys")?;
    let python_executable = sys.getattr("executable")?.extract::<String>()?;
    let commands = bloom_hearing_core::ExternalCommands {
        python_command: python_executable,
        ..bloom_hearing_core::ExternalCommands::default()
    };
    let output = match command {
        "init" => bloom_hearing_init::run_with_dependencies(&args, &commands, None),
        "transcribe" => bloom_hearing_transcribe::run_with_dependencies(&args, &commands, None),
        "review" => bloom_hearing_review::run_with_dependencies(&args, &commands, None),
        "qa" => bloom_hearing_qa::run_with_dependencies(&args, &commands, None),
        "voice-map" => bloom_hearing_voice_map::run_with_dependencies(&args, &commands, None),
        "manage-voice" => bloom_hearing_manage_voice::run_with_dependencies(&args, &commands, None),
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
