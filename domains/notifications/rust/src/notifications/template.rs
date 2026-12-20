//! Notification templates and `{{variable}}` rendering.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::notification::Channel;
use crate::error::{require_nonempty, ToolkitError, ToolkitResult};

/// One channel-specific template.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationTemplate {
    pub key: String,
    pub channel: Channel,
    pub subject: String,
    pub body: String,
}

/// Fully rendered message ready for a transport.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RenderedNotification {
    pub notification_id: String,
    pub principal_id: String,
    pub category: String,
    pub channel: Channel,
    pub destination: String,
    pub subject: String,
    pub body: String,
}

/// Replace `{{name}}` placeholders from `vars`. Unknown placeholders fail.
pub fn render_template(template: &str, vars: &BTreeMap<String, String>) -> ToolkitResult<String> {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            return Err(ToolkitError::rejected("unclosed template placeholder"));
        };
        let key = after[..end].trim();
        let key = require_nonempty(key, "template variable")?;
        let Some(value) = vars.get(&key) else {
            return Err(ToolkitError::rejected(format!(
                "missing template variable '{key}'"
            )));
        };
        out.push_str(value);
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    Ok(out)
}

impl NotificationTemplate {
    pub fn render(
        &self,
        notification_id: &str,
        principal_id: &str,
        category: &str,
        destination: &str,
        vars: &BTreeMap<String, String>,
    ) -> ToolkitResult<RenderedNotification> {
        Ok(RenderedNotification {
            notification_id: notification_id.to_string(),
            principal_id: principal_id.to_string(),
            category: category.to_string(),
            channel: self.channel,
            destination: destination.to_string(),
            subject: render_template(&self.subject, vars)?,
            body: render_template(&self.body, vars)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_placeholders_and_rejects_missing_vars() {
        let mut vars = BTreeMap::new();
        vars.insert("name".into(), "Ada".into());
        assert_eq!(
            render_template("Hello {{ name }}", &vars).unwrap(),
            "Hello Ada"
        );
        assert!(render_template("Hello {{missing}}", &vars).is_err());
        assert!(render_template("Hello {{name", &vars).is_err());
    }
}
