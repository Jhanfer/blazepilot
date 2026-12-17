pub mod configs;
mod i18n;
pub mod install_manager;
pub mod quick_access_manager;

pub trait Translate: Send + Sync {
    fn t(&self, key: &str) -> Box<str>;
    fn t_args(&self, key: &str, args: &[(&str, &str)]) -> Box<str>;
}
