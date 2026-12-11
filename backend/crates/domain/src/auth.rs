//! Reglas de la cuenta del panel: una sola cuenta, con sesión por cookie.

use chrono::TimeDelta;

/// Cuánto dura una sesión desde que se inicia.
pub const SESSION_TTL: TimeDelta = TimeDelta::days(7);
/// Longitud mínima de la contraseña.
pub const MIN_PASSWORD_CHARS: usize = 10;
/// Longitud máxima del nombre de usuario.
pub const MAX_USERNAME_CHARS: usize = 64;

/// La cuenta del panel, sin la contraseña.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct User {
    pub id: i64,
    pub username: String,
}

/// Nombre de usuario válido: de 1 a 64 caracteres, sin espacios ni
/// caracteres de control.
pub fn validate_username(name: &str) -> Result<(), String> {
    let chars = name.chars().count();
    if chars == 0 || chars > MAX_USERNAME_CHARS {
        return Err(format!(
            "el usuario debe tener entre 1 y {MAX_USERNAME_CHARS} caracteres"
        ));
    }
    if name.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("el usuario no puede llevar espacios".into());
    }
    Ok(())
}

/// Contraseña aceptable: al menos 10 caracteres. Larga mejor que rara.
pub fn validate_password(password: &str) -> Result<(), String> {
    if password.chars().count() < MIN_PASSWORD_CHARS {
        return Err(format!(
            "la contraseña debe tener al menos {MIN_PASSWORD_CHARS} caracteres"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usernames() {
        assert!(validate_username("admin").is_ok());
        assert!(validate_username("").is_err());
        assert!(validate_username("con espacio").is_err());
        assert!(validate_username(&"a".repeat(65)).is_err());
    }

    #[test]
    fn passwords() {
        assert!(validate_password("corta").is_err());
        assert!(validate_password("una frase larga").is_ok());
    }
}
