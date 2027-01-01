use core_types::{Amount, Currency};
use sqlx::{Connection, PgConnection, postgres::PgConnectOptions, types::BigDecimal};
use storage::pg::{MIGRATIONS, numeric};

#[tokio::test]
#[ignore = "run via tools/m0/postgres.py with an isolated PostgreSQL cluster"]
async fn migration_and_exact_values() -> Result<(), Box<dyn std::error::Error>> {
    let options = PgConnectOptions::new_without_pgpass()
        .host("127.0.0.1")
        .port(std::env::var("M0_PG_PORT")?.parse()?)
        .username("postgres")
        .database("postgres");
    // This test deliberately invalidates migration checksums. Give it its own
    // database so the runtime fixture can still migrate the default database.
    let mut admin = PgConnection::connect_with(&options).await?;
    sqlx::query("CREATE DATABASE migration_exact_values TEMPLATE template0")
        .execute(&mut admin)
        .await?;
    admin.close().await?;
    let mut db = PgConnection::connect_with(&options.database("migration_exact_values")).await?;
    MIGRATIONS.run(&mut db).await?;
    MIGRATIONS.run(&mut db).await?;
    sqlx::query("CREATE TEMP TABLE probe(id positive_id PRIMARY KEY, code currency_code NOT NULL, amount ledger_amount NOT NULL, at timestamptz NOT NULL DEFAULT now())")
        .execute(&mut db).await?;
    for invalid in [
        "(0,'USD',0)",
        "(1,'usd',1)",
        "(1,'USD',1e20)",
        "(1,'USD','NaN')",
    ] {
        assert!(
            sqlx::query(&format!(
                "INSERT INTO probe(id,code,amount) VALUES {invalid}"
            ))
            .execute(&mut db)
            .await
            .unwrap_err()
            .as_database_error()
            .is_some()
        );
    }
    let max = 10_i128.pow(28) - 1;
    let cases = [0, 1, -1, max, -max]
        .into_iter()
        .chain((-100..=100).map(|i| i * (max / 101)));
    for (i, atoms) in cases.enumerate() {
        let value = Amount::from_atoms(Currency::parse("USD")?, atoms)?;
        let (code, amount): (String, BigDecimal) = sqlx::query_as(
            "INSERT INTO probe(id,code,amount) VALUES ($1,$2,$3) RETURNING code::text,amount::numeric")
            .bind(i64::MAX - i as i64).bind(value.currency().code()).bind(numeric(&value))
            .fetch_one(&mut db).await?;
        assert_eq!(
            Amount::parse_exact(Currency::parse(&code)?, &amount.to_plain_string())?,
            value
        );
    }
    sqlx::query("UPDATE _sqlx_migrations SET checksum = ''")
        .execute(&mut db)
        .await?;
    assert!(matches!(
        MIGRATIONS.run(&mut db).await,
        Err(sqlx::migrate::MigrateError::VersionMismatch(1))
    ));
    Ok(())
}
