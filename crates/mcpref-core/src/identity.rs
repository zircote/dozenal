//! Who the server says it is.

use crate::IdentityError;

const NAME_LIMIT: usize = 200;
const DESCRIPTION_LIMIT: usize = 100;
const VERSION_LIMIT: usize = 255;

/// The name, version, and description that `server/discover` and the server card share.
///
/// The limits are those of the Server Cards schema, so that both can use the same values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    name: String,
    version: String,
    description: String,
}

impl Identity {
    /// Checks the parts and joins the namespace and project into one name.
    ///
    /// ```
    /// let id = mcpref_core::Identity::new("com.example", "weather", "1.0.0", "Weather tools")?;
    /// assert_eq!(id.name(), "com.example/weather");
    /// # Ok::<(), mcpref_core::IdentityError>(())
    /// ```
    pub fn new(
        namespace: &str,
        project: &str,
        version: &str,
        description: &str,
    ) -> Result<Self, IdentityError> {
        let name = format!("{namespace}/{project}");
        let namespace_ok = is_made_of(namespace, |c| matches!(c, '.' | '-'));
        let project_ok = is_made_of(project, |c| matches!(c, '.' | '-' | '_'));
        if !namespace_ok || !project_ok {
            return Err(IdentityError::Name { name });
        }
        // Every character is ASCII here, so bytes and characters are the same count.
        if name.len() > NAME_LIMIT {
            return Err(IdentityError::NameLength {
                length: name.len(),
                limit: NAME_LIMIT,
            });
        }
        let length = version.chars().count();
        if length == 0 || length > VERSION_LIMIT {
            return Err(IdentityError::Version {
                length,
                limit: VERSION_LIMIT,
            });
        }
        let length = description.chars().count();
        if length == 0 || length > DESCRIPTION_LIMIT {
            return Err(IdentityError::Description {
                length,
                limit: DESCRIPTION_LIMIT,
            });
        }
        Ok(Self {
            name,
            version: version.to_owned(),
            description: description.to_owned(),
        })
    }

    /// The full name, such as `com.example/weather`.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The version of the server.
    pub fn version(&self) -> &str {
        &self.version
    }

    /// One sentence on what the server does.
    pub fn description(&self) -> &str {
        &self.description
    }
}

fn is_made_of(text: &str, extra: impl Fn(char) -> bool) -> bool {
    !text.is_empty() && text.chars().all(|c| c.is_ascii_alphanumeric() || extra(c))
}
