//! Estado que el panel añade a una alerta, sin tocar los datos del modelo.

text_enum! {
    /// Estado de revisión de una alerta. Toda alerta nace `nueva`.
    AlertStatus {
        Nueva => "nueva",
        Revisada => "revisada",
        FalsaAlarma => "falsa_alarma",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statuses_use_contract_text() {
        let texts: Vec<_> = AlertStatus::ALL.iter().map(|s| s.as_str()).collect();
        assert_eq!(texts, ["nueva", "revisada", "falsa_alarma"]);
    }
}
