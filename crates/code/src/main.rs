//! Tess Code desktop and agent command entry point.

fn main() -> std::process::ExitCode {
    tess_ui::i18n::init();
    tess_code::run()
}
