//! ORM tables, queries, filters, ordering, and index-aware execution.

use std::cmp::Ordering;
use std::marker::PhantomData;
use std::ops::Bound;

use crate::btree::{KvEntry, PageSource, WriteBatch, prefix_end, tree_get, tree_scan};

type KeyBounds = (Bound<Vec<u8>>, Bound<Vec<u8>>);
use crate::codec::{Value, codec_err};
use crate::error::Error;
use crate::model::{Field, Id, IndexKind, Model, TableSchema, decode_schema, encode_schema};
use crate::pager::PagePtr;
use crate::store::Store;

/// Sort direction for `Query::order_by`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Order {
    Asc,
    Desc,
}

/// Predicate evaluated against rows of a `Model`.
#[derive(Debug, Clone, PartialEq)]
pub enum Filter {
    Eq(String, Value),
    Ne(String, Value),
    Lt(String, Value),
    Le(String, Value),
    Gt(String, Value),
    Ge(String, Value),
    StartsWith(String, String),
    Contains(String, String),
    IsNull(String),
    IsNotNull(String),
    And(Vec<Filter>),
    Or(Vec<Filter>),
    Not(Box<Filter>),
}

impl Filter {
    pub fn and(filters: impl Into<Vec<Filter>>) -> Self {
        Self::And(filters.into())
    }

    pub fn or(filters: impl Into<Vec<Filter>>) -> Self {
        Self::Or(filters.into())
    }

    pub(crate) fn matches(&self, fields: &[(&str, Value)]) -> bool {
        match self {
            Self::Eq(name, target) => lookup(fields, name) == target,
            Self::Ne(name, target) => lookup(fields, name) != target,
            Self::Lt(name, target) => matches_cmp(lookup(fields, name), target, Ordering::is_lt),
            Self::Le(name, target) => matches_cmp(lookup(fields, name), target, Ordering::is_le),
            Self::Gt(name, target) => matches_cmp(lookup(fields, name), target, Ordering::is_gt),
            Self::Ge(name, target) => matches_cmp(lookup(fields, name), target, Ordering::is_ge),
            Self::StartsWith(name, prefix) => match lookup(fields, name) {
                Value::String(s) => s.starts_with(prefix.as_str()),
                _ => false,
            },
            Self::Contains(name, needle) => match lookup(fields, name) {
                Value::String(s) => s.contains(needle.as_str()),
                _ => false,
            },
            Self::IsNull(name) => matches!(lookup(fields, name), Value::Null),
            Self::IsNotNull(name) => !matches!(lookup(fields, name), Value::Null),
            Self::And(list) => list.iter().all(|f| f.matches(fields)),
            Self::Or(list) => list.iter().any(|f| f.matches(fields)),
            Self::Not(inner) => !inner.matches(fields),
        }
    }
}

impl std::ops::Not for Filter {
    type Output = Self;

    fn not(self) -> Self::Output {
        Self::Not(Box::new(self))
    }
}

fn lookup<'a>(fields: &'a [(&str, Value)], name: &str) -> &'a Value {
    fields
        .iter()
        .find(|(k, _)| *k == name)
        .map_or(&Value::Null, |(_, v)| v)
}

fn matches_cmp(lhs: &Value, rhs: &Value, pred: fn(Ordering) -> bool) -> bool {
    if matches!(lhs, Value::Null) || matches!(rhs, Value::Null) {
        return false;
    }
    lhs.cmp_values(rhs).is_some_and(pred)
}

/// Auto-committing handle to an ORM table `T` on a `Store`.
pub struct Table<'a, T: Model> {
    pub(crate) store: &'a Store,
    pub(crate) _marker: PhantomData<T>,
}

impl<'a, T: Model> Table<'a, T> {
    pub fn insert(&self, model: T) -> Result<T::Id, Error> {
        self.store.write(|tx| insert_model(tx.batch, model))
    }

    pub fn update(&self, model: &T) -> Result<(), Error> {
        self.store.write(|tx| update_model(tx.batch, model))
    }

    pub fn get(&self, id: T::Id) -> Result<Option<T>, Error> {
        self.store
            .read(|tx| get_model::<T, _>(tx.pager, tx.root, &id))
    }

    pub fn delete(&self, id: T::Id) -> Result<bool, Error> {
        self.store.write(|tx| delete_model::<T>(tx.batch, &id))
    }

    pub fn all(&self) -> Result<Vec<T>, Error> {
        self.query().all()
    }

    pub fn count(&self) -> Result<usize, Error> {
        self.query().count()
    }

    pub fn query(&self) -> Query<'a, T> {
        Query {
            store: self.store,
            spec: QuerySpec::default(),
            _marker: PhantomData,
        }
    }
}

/// Read-only handle to an ORM table inside a `Store::read` transaction.
pub struct ReadTable<'a, 'b, T: Model> {
    pub(crate) pager: &'a mut crate::pager::Pager,
    pub(crate) root: PagePtr,
    pub(crate) _marker: PhantomData<&'b T>,
}

impl<T: Model> ReadTable<'_, '_, T> {
    pub fn get(&mut self, id: T::Id) -> Result<Option<T>, Error> {
        get_model::<T, _>(self.pager, self.root, &id)
    }

    pub fn find(&mut self, filter: Filter) -> Result<Vec<T>, Error> {
        let spec = QuerySpec {
            filters: vec![filter],
            ..Default::default()
        };
        execute_query::<T, _>(self.pager, self.root, &spec)
    }
}

/// Read-write handle to an ORM table inside a `Store::write` transaction.
pub struct TxTable<'a, 'b, T: Model> {
    pub(crate) batch: &'a mut WriteBatch<'b>,
    pub(crate) _marker: PhantomData<T>,
}

impl<T: Model> TxTable<'_, '_, T> {
    pub fn insert(&mut self, model: T) -> Result<T::Id, Error> {
        insert_model(self.batch, model)
    }

    pub fn update(&mut self, model: &T) -> Result<(), Error> {
        update_model(self.batch, model)
    }

    pub fn get(&mut self, id: T::Id) -> Result<Option<T>, Error> {
        let root = self.batch.root;
        get_model::<T, _>(self.batch, root, &id)
    }

    pub fn delete(&mut self, id: T::Id) -> Result<bool, Error> {
        delete_model::<T>(self.batch, &id)
    }

    pub fn find(&mut self, filter: Filter) -> Result<Vec<T>, Error> {
        let spec = QuerySpec {
            filters: vec![filter],
            ..Default::default()
        };
        let root = self.batch.root;
        execute_query::<T, _>(self.batch, root, &spec)
    }
}

#[derive(Default)]
struct QuerySpec {
    filters: Vec<Filter>,
    order_by: Option<(String, Order)>,
    limit: Option<usize>,
    offset: usize,
}

/// Fluent query builder over a `Table<T>`.
pub struct Query<'a, T: Model> {
    store: &'a Store,
    spec: QuerySpec,
    _marker: PhantomData<T>,
}

impl<T: Model> Query<'_, T> {
    pub fn filter(mut self, filter: Filter) -> Self {
        self.spec.filters.push(filter);
        self
    }

    pub fn order_by<V>(mut self, field: Field<T, V>, order: Order) -> Self {
        self.spec.order_by = Some((field.name().to_owned(), order));
        self
    }

    pub fn limit(mut self, limit: usize) -> Self {
        self.spec.limit = Some(limit);
        self
    }

    pub fn offset(mut self, offset: usize) -> Self {
        self.spec.offset = offset;
        self
    }

    pub fn all(self) -> Result<Vec<T>, Error> {
        self.store
            .read(|tx| execute_query::<T, _>(tx.pager, tx.root, &self.spec))
    }

    pub fn first(mut self) -> Result<Option<T>, Error> {
        self.spec.limit = Some(1);
        Ok(self.all()?.into_iter().next())
    }

    pub fn count(mut self) -> Result<usize, Error> {
        self.spec.order_by = None;
        self.spec.limit = None;
        self.spec.offset = 0;
        Ok(self.all()?.len())
    }

    pub fn exists(self) -> Result<bool, Error> {
        Ok(self.first()?.is_some())
    }

    pub fn delete(self) -> Result<usize, Error> {
        self.store.write(|tx| {
            let root = tx.batch.root;
            let rows = execute_query::<T, _>(tx.batch, root, &self.spec)?;
            let mut removed = 0;
            for row in rows {
                if delete_model::<T>(tx.batch, &row.id())? {
                    removed += 1;
                }
            }
            Ok(removed)
        })
    }
}

fn schema_key(table: &str) -> Vec<u8> {
    let mut key = Vec::with_capacity(3 + table.len());
    key.extend_from_slice(b"ms:");
    key.extend_from_slice(table.as_bytes());
    key
}

fn seq_key(table: &str) -> Vec<u8> {
    let mut key = Vec::with_capacity(3 + table.len());
    key.extend_from_slice(b"mq:");
    key.extend_from_slice(table.as_bytes());
    key
}

fn row_prefix(table: &str) -> Vec<u8> {
    let mut key = Vec::with_capacity(3 + table.len());
    key.extend_from_slice(b"t:");
    key.extend_from_slice(table.as_bytes());
    key.push(0);
    key
}

fn row_key(table: &str, pk_bytes: &[u8]) -> Vec<u8> {
    let mut key = row_prefix(table);
    key.extend_from_slice(pk_bytes);
    key
}

fn index_field_prefix(table: &str, field: &str) -> Vec<u8> {
    let mut key = Vec::with_capacity(4 + table.len() + field.len());
    key.extend_from_slice(b"i:");
    key.extend_from_slice(table.as_bytes());
    key.push(0);
    key.extend_from_slice(field.as_bytes());
    key.push(0);
    key
}

fn index_value_prefix(table: &str, field: &str, value: &Value) -> Vec<u8> {
    let mut key = index_field_prefix(table, field);
    value.encode_ordered(&mut key);
    key
}

fn index_entry_key(table: &str, field: &str, value: &Value, pk_bytes: &[u8]) -> Vec<u8> {
    let mut key = index_value_prefix(table, field, value);
    key.extend_from_slice(pk_bytes);
    key
}

fn check_schema_read<S: PageSource>(
    source: &mut S,
    root: PagePtr,
    schema: &TableSchema,
) -> Result<(), Error> {
    let Some(bytes) = tree_get(source, root, &schema_key(schema.table))? else {
        return Ok(());
    };
    validate_compatible(schema, &decode_schema(&bytes)?)
}

fn ensure_schema_write<T: Model>(
    batch: &mut WriteBatch<'_>,
    schema: &TableSchema,
) -> Result<(), Error> {
    let key = schema_key(schema.table);
    let Some(bytes) = batch.get(&key)? else {
        batch.set(&key, &encode_schema(schema))?;
        return Ok(());
    };
    let stored = decode_schema(&bytes)?;
    validate_compatible(schema, &stored)?;

    let encoded_now = encode_schema(schema);
    if encoded_now == bytes {
        return Ok(());
    }

    let mut added_indexes = Vec::new();
    for field in schema.fields {
        if field.index == IndexKind::None {
            continue;
        }
        let was_indexed = stored
            .iter()
            .find(|s| s.name == field.name)
            .is_some_and(|s| s.index != IndexKind::None);
        if !was_indexed {
            added_indexes.push(field.name);
        }
    }

    if !added_indexes.is_empty() {
        let rows = scan_all_rows(batch, schema.table)?;
        for (pk_bytes, raw) in rows {
            let model = T::decode_model(&raw)?;
            let fields = model.to_fields();
            for &name in &added_indexes {
                let val = lookup(&fields, name);
                if !matches!(val, Value::Null) {
                    let idx_key = index_entry_key(schema.table, name, val, &pk_bytes);
                    batch.set(&idx_key, &pk_bytes)?;
                }
            }
        }
    }

    batch.set(&key, &encoded_now)?;
    Ok(())
}

fn validate_compatible(
    schema: &TableSchema,
    stored: &[crate::model::StoredFieldDef],
) -> Result<(), Error> {
    for old in stored {
        let Some(cur) = schema.fields.iter().find(|f| f.name == old.name) else {
            continue;
        };
        if cur.kind != old.kind || cur.is_id != old.is_id {
            return Err(Error::SchemaMismatch {
                table: schema.table.to_owned(),
                detail: format!("column `{}` type changed", old.name),
            });
        }
    }
    Ok(())
}

fn insert_model<T: Model>(batch: &mut WriteBatch<'_>, mut model: T) -> Result<T::Id, Error> {
    let schema = T::schema();
    ensure_schema_write::<T>(batch, &schema)?;

    if model.id().is_unset() {
        let s_key = seq_key(schema.table);
        let current = match batch.get(&s_key)? {
            Some(bytes) if bytes.len() == 8 => u64::from_le_bytes(
                bytes
                    .try_into()
                    .map_err(|_| codec_err("invalid sequence counter"))?,
            ),
            Some(_) => return Err(codec_err("invalid sequence counter")),
            None => 0,
        };
        let next = current + 1;
        let Some(auto_id) = T::Id::from_auto(next) else {
            return Err(codec_err("primary key cannot be auto-assigned"));
        };
        batch.set(&s_key, &next.to_le_bytes())?;
        model.set_id(auto_id);
    }

    let id = model.id();
    let pk_bytes = id.encode_key();
    let r_key = row_key(schema.table, &pk_bytes);
    if batch.get(&r_key)?.is_some() {
        let id_field = schema
            .fields
            .iter()
            .find(|f| f.is_id)
            .map_or("id", |f| f.name);
        return Err(Error::UniqueViolation {
            table: schema.table.to_owned(),
            field: id_field.to_owned(),
        });
    }

    let fields = model.to_fields();
    check_unique_constraints(batch, &schema, &fields, &pk_bytes)?;
    batch.set(&r_key, &model.encode_model())?;
    write_indexes(batch, &schema, &fields, &pk_bytes)?;
    Ok(id)
}

fn update_model<T: Model>(batch: &mut WriteBatch<'_>, model: &T) -> Result<(), Error> {
    let schema = T::schema();
    ensure_schema_write::<T>(batch, &schema)?;

    let pk_bytes = model.id().encode_key();
    let r_key = row_key(schema.table, &pk_bytes);
    let Some(old_raw) = batch.get(&r_key)? else {
        return Err(Error::NotFound {
            table: schema.table.to_owned(),
        });
    };
    let old_model = T::decode_model(&old_raw)?;
    let old_fields = old_model.to_fields();
    let new_fields = model.to_fields();

    check_unique_constraints(batch, &schema, &new_fields, &pk_bytes)?;
    remove_indexes(batch, &schema, &old_fields, &pk_bytes)?;
    batch.set(&r_key, &model.encode_model())?;
    write_indexes(batch, &schema, &new_fields, &pk_bytes)?;
    Ok(())
}

fn delete_model<T: Model>(batch: &mut WriteBatch<'_>, id: &T::Id) -> Result<bool, Error> {
    let schema = T::schema();
    let root = batch.root;
    check_schema_read(batch, root, &schema)?;

    let pk_bytes = id.encode_key();
    let r_key = row_key(schema.table, &pk_bytes);
    let Some(old_raw) = batch.get(&r_key)? else {
        return Ok(false);
    };
    let old_model = T::decode_model(&old_raw)?;
    let old_fields = old_model.to_fields();
    remove_indexes(batch, &schema, &old_fields, &pk_bytes)?;
    batch.remove(&r_key)?;
    Ok(true)
}

fn get_model<T: Model, S: PageSource>(
    source: &mut S,
    root: PagePtr,
    id: &T::Id,
) -> Result<Option<T>, Error> {
    let schema = T::schema();
    check_schema_read(source, root, &schema)?;
    let pk_bytes = id.encode_key();
    let Some(raw) = tree_get(source, root, &row_key(schema.table, &pk_bytes))? else {
        return Ok(None);
    };
    Ok(Some(T::decode_model(&raw)?))
}

fn check_unique_constraints(
    batch: &mut WriteBatch<'_>,
    schema: &TableSchema,
    fields: &[(&str, Value)],
    pk_bytes: &[u8],
) -> Result<(), Error> {
    for def in schema.fields {
        if def.index != IndexKind::Unique {
            continue;
        }
        let val = lookup(fields, def.name);
        if matches!(val, Value::Null) {
            continue;
        }
        let prefix = index_value_prefix(schema.table, def.name, val);
        let end = prefix_end(&prefix);
        let hits = batch.scan(
            Bound::Included(&prefix),
            end.as_deref().map_or(Bound::Unbounded, Bound::Excluded),
        )?;
        if hits.iter().any(|(_, existing_pk)| existing_pk != pk_bytes) {
            return Err(Error::UniqueViolation {
                table: schema.table.to_owned(),
                field: def.name.to_owned(),
            });
        }
    }
    Ok(())
}

fn write_indexes(
    batch: &mut WriteBatch<'_>,
    schema: &TableSchema,
    fields: &[(&str, Value)],
    pk_bytes: &[u8],
) -> Result<(), Error> {
    for def in schema.fields {
        if def.index == IndexKind::None {
            continue;
        }
        let val = lookup(fields, def.name);
        if matches!(val, Value::Null) {
            continue;
        }
        let key = index_entry_key(schema.table, def.name, val, pk_bytes);
        batch.set(&key, pk_bytes)?;
    }
    Ok(())
}

fn remove_indexes(
    batch: &mut WriteBatch<'_>,
    schema: &TableSchema,
    fields: &[(&str, Value)],
    pk_bytes: &[u8],
) -> Result<(), Error> {
    for def in schema.fields {
        if def.index == IndexKind::None {
            continue;
        }
        let val = lookup(fields, def.name);
        if matches!(val, Value::Null) {
            continue;
        }
        let key = index_entry_key(schema.table, def.name, val, pk_bytes);
        batch.remove(&key)?;
    }
    Ok(())
}

fn execute_query<T: Model, S: PageSource>(
    source: &mut S,
    root: PagePtr,
    spec: &QuerySpec,
) -> Result<Vec<T>, Error> {
    let schema = T::schema();
    check_schema_read(source, root, &schema)?;

    let raw_rows = match choose_index_scan(&schema, &spec.filters) {
        Some((start, end)) => {
            let mut entries = Vec::new();
            tree_scan(
                source,
                root,
                bound_as_slice(&start),
                bound_as_slice(&end),
                &mut entries,
            )?;
            let mut rows = Vec::with_capacity(entries.len());
            for (_, pk_bytes) in entries {
                if let Some(raw) = tree_get(source, root, &row_key(schema.table, &pk_bytes))? {
                    rows.push(raw);
                }
            }
            rows
        }
        None => {
            let prefix = row_prefix(schema.table);
            let end = prefix_end(&prefix);
            let mut entries = Vec::new();
            tree_scan(
                source,
                root,
                Bound::Included(&prefix),
                end.as_deref().map_or(Bound::Unbounded, Bound::Excluded),
                &mut entries,
            )?;
            entries.into_iter().map(|(_, raw)| raw).collect()
        }
    };

    let mut matched = Vec::new();
    for raw in raw_rows {
        let model = T::decode_model(&raw)?;
        let fields = model.to_fields();
        if spec.filters.iter().all(|f| f.matches(&fields)) {
            matched.push(model);
        }
    }

    if let Some((col, order)) = &spec.order_by {
        matched.sort_by(|a, b| {
            let va = a.field_value(col).unwrap_or(Value::Null);
            let vb = b.field_value(col).unwrap_or(Value::Null);
            let ord = va.cmp_values(&vb).unwrap_or(Ordering::Equal);
            match order {
                Order::Asc => ord,
                Order::Desc => ord.reverse(),
            }
        });
    }

    let iter = matched.into_iter().skip(spec.offset);
    let results = match spec.limit {
        Some(limit) => iter.take(limit).collect(),
        None => iter.collect(),
    };
    Ok(results)
}

fn choose_index_scan(schema: &TableSchema, filters: &[Filter]) -> Option<KeyBounds> {
    for filter in filters {
        match filter {
            Filter::Eq(field, val) if !matches!(val, Value::Null) && is_indexed(schema, field) => {
                let prefix = index_value_prefix(schema.table, field, val);
                let end = prefix_end(&prefix).map_or(Bound::Unbounded, Bound::Excluded);
                return Some((Bound::Included(prefix), end));
            }
            Filter::Ge(field, val) if !matches!(val, Value::Null) && is_indexed(schema, field) => {
                let start = index_value_prefix(schema.table, field, val);
                let field_prefix = index_field_prefix(schema.table, field);
                let end = prefix_end(&field_prefix).map_or(Bound::Unbounded, Bound::Excluded);
                return Some((Bound::Included(start), end));
            }
            Filter::Gt(field, val) if !matches!(val, Value::Null) && is_indexed(schema, field) => {
                let val_prefix = index_value_prefix(schema.table, field, val);
                let start = prefix_end(&val_prefix)?;
                let field_prefix = index_field_prefix(schema.table, field);
                let end = prefix_end(&field_prefix).map_or(Bound::Unbounded, Bound::Excluded);
                return Some((Bound::Included(start), end));
            }
            Filter::Lt(field, val) if !matches!(val, Value::Null) && is_indexed(schema, field) => {
                let start = index_field_prefix(schema.table, field);
                let end = index_value_prefix(schema.table, field, val);
                return Some((Bound::Included(start), Bound::Excluded(end)));
            }
            Filter::Le(field, val) if !matches!(val, Value::Null) && is_indexed(schema, field) => {
                let start = index_field_prefix(schema.table, field);
                let val_prefix = index_value_prefix(schema.table, field, val);
                let end = prefix_end(&val_prefix).map_or(Bound::Unbounded, Bound::Excluded);
                return Some((Bound::Included(start), end));
            }
            Filter::StartsWith(field, prefix_str) if is_indexed(schema, field) => {
                let mut start = index_field_prefix(schema.table, field);
                start.push(5);
                for &b in prefix_str.as_bytes() {
                    if b == 0 {
                        start.push(0);
                        start.push(0xFF);
                    } else {
                        start.push(b);
                    }
                }
                let end = prefix_end(&start).map_or(Bound::Unbounded, Bound::Excluded);
                return Some((Bound::Included(start), end));
            }
            _ => {}
        }
    }
    None
}

fn is_indexed(schema: &TableSchema, field: &str) -> bool {
    schema
        .fields
        .iter()
        .any(|f| f.name == field && f.index != IndexKind::None)
}

fn bound_as_slice(bound: &Bound<Vec<u8>>) -> Bound<&[u8]> {
    match bound {
        Bound::Included(v) => Bound::Included(v.as_slice()),
        Bound::Excluded(v) => Bound::Excluded(v.as_slice()),
        Bound::Unbounded => Bound::Unbounded,
    }
}

fn scan_all_rows(batch: &mut WriteBatch<'_>, table: &str) -> Result<Vec<KvEntry>, Error> {
    let prefix = row_prefix(table);
    let end = prefix_end(&prefix);
    let entries = batch.scan(
        Bound::Included(&prefix),
        end.as_deref().map_or(Bound::Unbounded, Bound::Excluded),
    )?;
    let prefix_len = prefix.len();
    Ok(entries
        .into_iter()
        .map(|(k, v)| (k[prefix_len..].to_vec(), v))
        .collect())
}
