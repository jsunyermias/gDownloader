use std::rc::Rc;

pub mod login;
pub mod onefichiercom;

/// The fields to log in to a hoster.
pub trait HosterAccountBuilder {
    fn group(&self) -> adw::PreferencesGroup;
    /// The user name and the password to give JDownloader.
    fn credentials(&self) -> (String, String);
    /// Starts with the one that an account has.
    fn set_username(&self, _username: &str) {}
    /// Those that the password of [`Self::credentials`] may come from.
    fn password_rows(&self) -> Vec<adw::PasswordEntryRow>;
}

pub fn builder_for(hoster: &str) -> Rc<dyn HosterAccountBuilder> {
    if hoster.to_lowercase().contains("1fichier") {
        Rc::new(onefichiercom::OneFichierCom::new())
    } else {
        Rc::new(login::Login::new())
    }
}
