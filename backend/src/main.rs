use nids_backend::config::{Config, ConfigError};

fn main() -> Result<(), ConfigError> {
    // Sin `.env` se usan las variables del entorno.
    dotenvy::dotenv().ok();
    let config = Config::from_env()?;
    println!("{config:?}");
    Ok(())
}
