use std::collections::BTreeSet;

use df_driver_api::DriverError;

use crate::{RedisSession, error};

pub(crate) async fn list(session: &mut RedisSession) -> Result<Vec<String>, DriverError> {
    let info = match session.run(&["INFO", "keyspace"]).await {
        Ok(reply) => {
            redis::from_redis_value::<String>(reply).map_err(|_| error::unexpected("INFO"))?
        }
        // A user limited to some commands can still browse the database it connects to.
        Err(err) if err.code.as_deref() == Some("NOPERM") => String::new(),
        Err(err) => return Err(err),
    };
    let numbers: BTreeSet<u32> = with_keys(&info).chain(session.home.parse().ok()).collect();
    Ok(numbers.iter().map(u32::to_string).collect())
}

/// The databases named in lines such as `db0:keys=6,expires=0`: those that have keys.
fn with_keys(info: &str) -> impl Iterator<Item = u32> {
    info.lines()
        .filter_map(|line| line.strip_prefix("db")?.split_once(':')?.0.parse().ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_databases_that_have_keys() {
        let info = "# Keyspace\r\ndb0:keys=6,expires=0\r\ndb12:keys=1,expires=0\r\n";
        assert_eq!(with_keys(info).collect::<Vec<_>>(), [0, 12]);
        assert_eq!(with_keys("# Keyspace\r\n").count(), 0);
    }
}
