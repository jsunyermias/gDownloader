pub mod account_manager;
pub mod extension_manager;
pub mod general;
pub mod notifications;
pub mod package_manager;
pub mod scripts;

pub use account_manager::{error_text, AccountManagerPage};
pub use extension_manager::ExtensionManagerPage;
pub use general::GeneralSettingsPage;
pub use notifications::NotificationsPage;
pub use package_manager::PackageManagerPage;
pub use scripts::ScriptsPage;
