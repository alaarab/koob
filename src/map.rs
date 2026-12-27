//! Navigate a program without running it.
mod join;

pub(crate) fn run(path: &str, args: &[String]) -> Result<(), String> {
    match args {
        [flag, left, right] if flag == "--join" => join::check(std::path::Path::new(path), left, right),
        _ => Err(format!("usage: {} map PATH --join LEFT RIGHT", crate::NAME)),
    }
}
