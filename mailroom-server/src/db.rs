//! The Postgres connection, shaped like the small part of rusqlite the server used.
use postgres::types::ToSql;
use std::cell::RefCell;

pub type Result<T> = std::result::Result<T, postgres::Error>;

/// Numbers are `bigint` in the schema, and flags are 0 or 1.
pub trait Param { fn boxed(&self) -> Box<dyn ToSql + Sync + '_>; }
impl Param for i64 { fn boxed(&self) -> Box<dyn ToSql + Sync + '_> { Box::new(*self) } }
impl Param for i32 { fn boxed(&self) -> Box<dyn ToSql + Sync + '_> { Box::new(i64::from(*self)) } }
impl Param for bool { fn boxed(&self) -> Box<dyn ToSql + Sync + '_> { Box::new(i64::from(*self)) } }
impl Param for str { fn boxed(&self) -> Box<dyn ToSql + Sync + '_> { Box::new(self) } }
impl Param for Vec<u8> { fn boxed(&self) -> Box<dyn ToSql + Sync + '_> { Box::new(self.as_slice()) } }
impl Param for String { fn boxed(&self) -> Box<dyn ToSql + Sync + '_> { Box::new(self.as_str()) } }
impl<T: Param + ?Sized> Param for &T { fn boxed(&self) -> Box<dyn ToSql + Sync + '_> { (**self).boxed() } }
impl<T: ToSql + Sync> Param for Option<T> { fn boxed(&self) -> Box<dyn ToSql + Sync + '_> { Box::new(self) } }

#[macro_export]
macro_rules! params {
    ($($value:expr),* $(,)?) => { &[$(&$value as &dyn $crate::db::Param),*][..] };
}

pub trait Column: Sized { fn read(row: &postgres::Row, i: usize) -> Result<Self>; }
impl Column for i64 { fn read(r: &postgres::Row, i: usize) -> Result<Self> { r.try_get(i) } }
impl Column for bool { fn read(r: &postgres::Row, i: usize) -> Result<Self> { r.try_get::<_, i64>(i).map(|n| n != 0) } }
impl Column for Vec<u8> { fn read(r: &postgres::Row, i: usize) -> Result<Self> { r.try_get(i) } }
impl Column for String { fn read(r: &postgres::Row, i: usize) -> Result<Self> { r.try_get(i) } }
impl<T> Column for Option<T> where for<'a> T: postgres::types::FromSql<'a> {
    fn read(r: &postgres::Row, i: usize) -> Result<Self> { r.try_get(i) }
}

pub struct Row(postgres::Row);
impl Row {
    pub fn get<T: Column>(&self, i: usize) -> Result<T> { T::read(&self.0, i) }
}

/// The client blocks, so inside the web server it has to step off the async worker first.
fn blocking<T>(work: impl FnOnce() -> T) -> T {
    match tokio::runtime::Handle::try_current() {
        Ok(_) => tokio::task::block_in_place(work),
        Err(_) => work(),
    }
}

pub struct Connection { client: RefCell<postgres::Client>, url: String, schema: String }

fn connect(url: &str, schema: &str) -> std::result::Result<postgres::Client, Box<dyn std::error::Error>> {
    let mut roots = rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
    // Supabase signs its database certificates with its own authority.
    if let Ok(path) = std::env::var("MAILROOM_DB_CA") {
        for cert in rustls_pemfile::certs(&mut std::io::BufReader::new(std::fs::File::open(&path)?)) {
            roots.add(cert?)?;
        }
    }
    let provider = std::sync::Arc::new(rustls::crypto::ring::default_provider());
    let tls = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .with_root_certificates(roots)
        .with_no_client_auth();
    let mut client = postgres::Client::connect(url, tokio_postgres_rustls::MakeRustlsConnect::new(tls))?;
    client.batch_execute(&format!("SET search_path = {schema}"))?;
    Ok(client)
}

impl Connection {
    /// Connects and brings `schema` up to date.
    pub fn open(url: &str, schema: &str) -> std::result::Result<Self, Box<dyn std::error::Error>> {
        blocking(|| {
            let mut client = connect(url, schema)?;
            client.batch_execute(&include_str!("schema.sql").replace("search_path = mailroom", &format!("search_path = {schema}"))
                .replace("SCHEMA IF NOT EXISTS mailroom", &format!("SCHEMA IF NOT EXISTS {schema}"))
                .replace("schemaname = 'mailroom'", &format!("schemaname = '{schema}'"))
                .replace("ALTER TABLE mailroom.", &format!("ALTER TABLE {schema}."))
                .replace("IN SCHEMA mailroom", &format!("IN SCHEMA {schema}")))?;
            Ok(Self { client: RefCell::new(client), url: url.into(), schema: schema.into() })
        })
    }

    fn run<T>(&self, work: impl FnOnce(&mut postgres::Client) -> Result<T>) -> Result<T> {
        blocking(|| {
            let mut client = self.client.borrow_mut();
            // Hosted databases drop idle connections; open a new one rather than failing forever.
            if client.is_closed() || client.is_valid(std::time::Duration::from_secs(5)).is_err() {
                match connect(&self.url, &self.schema) {
                    Ok(fresh) => *client = fresh,
                    Err(e) => eprintln!("database reconnect failed: {e}"),
                }
            }
            work(&mut client)
        })
    }

    pub fn execute(&self, sql: &str, params: &[&dyn Param]) -> Result<u64> {
        let boxed: Vec<_> = params.iter().map(|p| p.boxed()).collect();
        let refs: Vec<_> = boxed.iter().map(|b| b.as_ref()).collect();
        self.run(|c| c.execute(sql, &refs))
    }

    pub fn query<T>(&self, sql: &str, params: &[&dyn Param], map: impl FnMut(&Row) -> Result<T>) -> Result<Vec<T>> {
        let boxed: Vec<_> = params.iter().map(|p| p.boxed()).collect();
        let refs: Vec<_> = boxed.iter().map(|b| b.as_ref()).collect();
        let rows = self.run(|c| c.query(sql, &refs))?;
        rows.into_iter().map(Row).collect::<Vec<_>>().iter().map(map).collect()
    }

    /// The first row, if there is one.
    pub fn find<T>(&self, sql: &str, params: &[&dyn Param], map: impl FnMut(&Row) -> Result<T>) -> Result<Option<T>> {
        Ok(self.query(sql, params, map)?.into_iter().next())
    }

    /// For queries that always return a row, such as COUNT or RETURNING.
    pub fn one(&self, sql: &str, params: &[&dyn Param]) -> Result<i64> {
        let boxed: Vec<_> = params.iter().map(|p| p.boxed()).collect();
        let refs: Vec<_> = boxed.iter().map(|b| b.as_ref()).collect();
        self.run(|c| c.query_one(sql, &refs)?.try_get(0))
    }
}
