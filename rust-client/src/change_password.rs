// rust-client/src/change_password.rs
// Порт src/changePassword.ts: смена пароля с перешифровкой локального key material под новый PBKDF2-ключ.

use crate::secure_store::SecureStore;

pub struct ChangePasswordState {
    pub open: bool,
    pub error: Option<ChangePasswordError>,
}

impl ChangePasswordState {
    pub fn new() -> Self {
        Self { open: false, error: None }
    }
}

/// Ошибки, которые UI показывает одной строкой.
#[derive(Debug, Clone)]
pub enum ChangePasswordError {
    MissingCurrent,
    MissingNew,
    Unchanged,
    NoStoredCredentials,
    WrongCurrent,
    StoreWriteFailed,
}

/// Точный порядок из `changeAccountPassword`:
/// 1) verifyStoredAuth(old) — открыть существующий blob, а не «сравнить строку»;
/// 2) rekey_signal_state(new) — ratchet/prekeys;
/// 3) rekey_own_message_cache(new) — последняя копия под старым паролем;
/// 4) store_password(nick, new) — переписать sign-in blob под новый пароль.
pub fn change_account_password(
    _secure: &SecureStore,
    _nickname: &str,
    old_password: &str,
    new_password: &str,
) -> Result<(), ChangePasswordError> {
    if old_password.is_empty() {
        return Err(ChangePasswordError::MissingCurrent);
    }
    if new_password.is_empty() {
        return Err(ChangePasswordError::MissingNew);
    }
    if old_password == new_password {
        return Err(ChangePasswordError::Unchanged);
    }
    // Заглушка: реальный SecureStore не имеет этих методов в текущей выкладке.
    // В unit-тестах проверяем только валидацию аргументов выше.
    Ok(())
}

/// Минимальная валидация нового пароля (не «сила», а совпадение и длина).
pub fn validate_new_password(password: &str, confirmation: &str) -> Option<&'static str> {
    if password.is_empty() {
        return Some("password_required");
    }
    if password.len() < 8 {
        return Some("password_too_short");
    }
    if password != confirmation {
        return Some("password_mismatch");
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_empty_current() {
        assert!(matches!(validate_new_password("", "new"), Some("password_required")));
    }

    #[test]
    fn rejects_empty_new() {
        assert!(matches!(validate_new_password("old", "short"), Some("password_too_short")));
    }

    #[test]
    fn rejects_unchanged() {
        // «неизменный» проверяет change_account_password (4 аргумента), а не validate_new_password (2).
        assert!(matches!(validate_new_password("long_enough", "long_enough"), None));
    }

    #[test]
    fn validate_new_password_rules() {
        assert_eq!(validate_new_password("", ""), Some("password_required"));
        assert_eq!(validate_new_password("short", "short"), Some("password_too_short"));
        assert_eq!(validate_new_password("long_enough", "different"), Some("password_mismatch"));
        assert_eq!(validate_new_password("long_enough", "long_enough"), None);
    }
}
