use serde_json::Value;

use super::{Direction, Session, path::Path, walk::TYPE_KEY};
use crate::{
    ids::ObjectKey,
    report::{Change, Report, SecretSource},
    schema::{Schema, SchemaDef, Type, TypeDef},
};

struct TenantSecrets<'a> {
    schema: &'a Schema,
    report: &'a mut Report,
    key: &'a ObjectKey,
    tenant: &'a ObjectKey,
    is_copy: bool,
    path: Path,
}

impl Session<'_> {
    pub(super) fn report_tenant_secrets(
        &self,
        report: &mut Report,
        key: &ObjectKey,
        tenant: &ObjectKey,
        is_copy: bool,
        object: &str,
        value: &Value,
    ) {
        if self.direction == Direction::Forward {
            TenantSecrets {
                schema: self.target,
                report,
                key,
                tenant,
                is_copy,
                path: Path::default(),
            }
            .object(object, value);
        }
    }
}

impl TenantSecrets<'_> {
    fn object(&mut self, name: &str, value: &Value) {
        let schema = self.schema;
        let (Some(def), Value::Object(map)) = (schema.schema(name), value) else {
            return;
        };
        let fields = match def {
            SchemaDef::Single(fields) => Some(fields),
            SchemaDef::Union(_) => map
                .get(TYPE_KEY)
                .and_then(Value::as_str)
                .and_then(|variant| def.variant(variant))
                .and_then(|variant| variant.schema.as_ref()),
        };
        let Some(fields) = fields else {
            return;
        };
        if let Some(source) = SecretSource::of(fields) {
            self.report.push(
                self.key,
                self.path.as_str(),
                Change::TenantSecret {
                    source,
                    tenant: self.tenant.clone(),
                    is_copy: self.is_copy,
                },
            );
            return;
        }
        let Some(fields) = schema.fields(fields) else {
            return;
        };
        for (name, value) in map {
            if let Some(property) = fields.property(name) {
                self.path.push(name);
                self.value(&property.ty, value);
                self.path.pop();
            }
        }
    }

    fn value(&mut self, ty: &TypeDef, value: &Value) {
        match (&ty.ty, value) {
            (Type::Object(name), _) => self.object(name, value),
            (Type::ObjectList { schema, .. }, Value::Object(items)) => {
                for (index, item) in items {
                    self.path.push(index);
                    self.object(schema, item);
                    self.path.pop();
                }
            }
            (Type::Map { value: ty, .. }, Value::Object(entries)) => {
                for (key, entry) in entries {
                    self.path.push(key);
                    self.value(ty, entry);
                    self.path.pop();
                }
            }
            _ => (),
        }
    }
}
