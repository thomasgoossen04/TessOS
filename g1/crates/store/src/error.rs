//! Error type for `g1-store`.

g1_core::error! {
    /// Failure returned by store operations.
    pub enum Error {
        /// Underlying filesystem I/O failure.
        Io { source: std::io::Error } => "store i/o error: {source}",
        /// A page or superblock failed integrity verification and could not be repaired.
        Corrupt { detail: String } => "store data corrupt: {detail}",
        /// The path does not contain a valid or supported store format.
        InvalidFormat { detail: String } => "invalid store format: {detail}",
        /// Invalid option passed when opening a store.
        InvalidOption { detail: String } => "invalid store option: {detail}",
        /// The store is already locked by another handle or process.
        Locked => "store is already locked",
        /// The requested interface is disabled by the store's `StoreMode`.
        ModeDisabled { mode: &'static str } => "store mode disabled: {mode}",
        /// A key exceeded the maximum allowed byte length.
        KeyTooLarge { len: usize, max: usize } => "key too large: {len} bytes (max {max})",
        /// A value could not be encoded or decoded.
        Codec { detail: String } => "store codec error: {detail}",
        /// A table's on-disk schema does not match the Rust `Model` definition.
        SchemaMismatch { table: String, detail: String } => "schema mismatch for table `{table}`: {detail}",
        /// Inserting or updating a row violated a unique index or duplicate primary key.
        UniqueViolation { table: String, field: String } => "unique constraint violated on `{table}.{field}`",
        /// A row referenced by `update` or `delete` does not exist.
        NotFound { table: String } => "row not found in table `{table}`",
        /// A vector is empty, holds NaN or infinity, or has the wrong number of dimensions.
        InvalidVector { detail: String } => "invalid vector: {detail}",
        /// A caller-supplied closure rejected a transaction.
        Aborted { detail: String } => "transaction aborted: {detail}",
    }
}
