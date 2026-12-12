// SPDX-License-Identifier: MPL-2.0
//! Deployment executor

use crate::{Mustfile, MustfileError, Platform, Result, Task};
use std::collections::HashSet;
use std::process::Command;

pub struct DeploymentExecutor {
    platform: Platform,
}

impl DeploymentExecutor {
    pub fn new(platform: Platform) -> Self {
        Self { platform }
    }

    /// Deploy a complete Mustfile
    pub async fn deploy(&self, mustfile: &Mustfile) -> Result<()> {
        println!("Deploying {} v{}", mustfile.project.name, mustfile.project.version);
        println!("Platform: {} ({})", self.platform.os, self.platform.arch);
        println!("Package Manager: {}", self.platform.package_manager());
        println!();

        // Validate global requirements
        mustfile.validate_requirements()?;

        // Execute tasks in dependency order
        let task_order = self.resolve_dependencies(&mustfile)?;

        for task_name in task_order {
            if let Some(task) = mustfile.tasks.get(&task_name) {
                self.execute_task(&task_name, task)?;
            }
        }

        println!("\n✅ Deployment complete!");
        Ok(())
    }

    /// Resolve task dependencies using topological sort
    fn resolve_dependencies(&self, mustfile: &Mustfile) -> Result<Vec<String>> {
        let mut visited = HashSet::new();
        let mut visiting = HashSet::new();
        let mut stack = Vec::new();

        for task_name in mustfile.tasks.keys() {
            if !visited.contains(task_name) {
                self.visit_task(task_name, mustfile, &mut visited, &mut visiting, &mut stack)?;
            }
        }

        // Post-order DFS already places every dependency before its dependents.
        Ok(stack)
    }

    /// Visit a task and its dependencies (DFS)
    fn visit_task(
        &self,
        task_name: &str,
        mustfile: &Mustfile,
        visited: &mut HashSet<String>,
        visiting: &mut HashSet<String>,
        stack: &mut Vec<String>,
    ) -> Result<()> {
        if visited.contains(task_name) {
            return Ok(());
        }

        if !visiting.insert(task_name.to_string()) {
            return Err(MustfileError::DeploymentError(format!(
                "Dependency cycle at task '{}'",
                task_name
            )));
        }

        if let Some(task) = mustfile.tasks.get(task_name) {
            // Visit dependencies first
            for dep in &task.depends_on {
                if !mustfile.tasks.contains_key(dep) {
                    return Err(MustfileError::DeploymentError(
                        format!("Task '{}' depends on unknown task '{}'", task_name, dep)
                    ));
                }
                self.visit_task(dep, mustfile, visited, visiting, stack)?;
            }
        }

        visiting.remove(task_name);
        visited.insert(task_name.to_string());
        stack.push(task_name.to_string());
        Ok(())
    }

    /// Execute a single task
    fn execute_task(&self, name: &str, task: &Task) -> Result<()> {
        println!("→ Running task: {}", name);
        if let Some(desc) = &task.description {
            println!("  {}", desc);
        }

        // Check task requirements
        for file in &task.requirements.must_have {
            if !std::path::Path::new(file).exists() {
                return Err(MustfileError::RequirementError(
                    format!("Task '{}' requires missing file: {}", name, file)
                ));
            }
        }

        // Execute commands
        for (i, cmd) in task.run.iter().enumerate() {
            println!("  [{}] {}", i + 1, cmd);
            self.execute_command(cmd)?;
        }

        println!("  ✓ Task '{}' complete", name);
        Ok(())
    }

    /// Execute a shell command
    fn execute_command(&self, cmd: &str) -> Result<()> {
        let status = Command::new("sh")
            .arg("-c")
            .arg(cmd)
            .status()
            .map_err(|e| MustfileError::DeploymentError(
                format!("Failed to execute command: {}", e)
            ))?;

        if !status.success() {
            return Err(MustfileError::DeploymentError(
                format!("Command failed with exit code: {:?}", status.code())
            ));
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::ProjectMetadata;
    use crate::{Requirements, TargetType};
    use std::collections::HashMap;

    #[test]
    fn test_resolve_dependencies() {
        let platform = Platform {
            os: "linux".to_string(),
            arch: "x86_64".to_string(),
            target_type: TargetType::StandardPc,
            is_immutable: false,
            deployment_priority: "nala".to_string(),
        };

        let executor = DeploymentExecutor::new(platform);

        let mut tasks = HashMap::new();
        tasks.insert("a".to_string(), Task {
            description: None,
            run: vec!["echo a".to_string()],
            requirements: Requirements::default(),
            depends_on: vec!["b".to_string()],
        });
        tasks.insert("b".to_string(), Task {
            description: None,
            run: vec!["echo b".to_string()],
            requirements: Requirements::default(),
            depends_on: vec![],
        });

        let mustfile = Mustfile {
            project: ProjectMetadata {
                name: "test".to_string(),
                version: "1.0.0".to_string(),
                description: None,
            },
            tasks,
            requirements: Requirements::default(),
            variables: HashMap::new(),
        };

        let order = executor.resolve_dependencies(&mustfile).unwrap();
        // b must come before a
        assert_eq!(order, vec!["b".to_string(), "a".to_string()]);
    }

    fn mustfile_with(edges: &[(&str, &[&str])]) -> Mustfile {
        let mut tasks = HashMap::new();
        for (name, deps) in edges {
            tasks.insert(name.to_string(), Task {
                description: None,
                run: vec![],
                requirements: Requirements::default(),
                depends_on: deps.iter().map(|d| d.to_string()).collect(),
            });
        }
        Mustfile {
            project: ProjectMetadata {
                name: "test".to_string(),
                version: "1.0.0".to_string(),
                description: None,
            },
            tasks,
            requirements: Requirements::default(),
            variables: HashMap::new(),
        }
    }

    fn test_executor() -> DeploymentExecutor {
        DeploymentExecutor::new(Platform {
            os: "linux".to_string(),
            arch: "x86_64".to_string(),
            target_type: TargetType::StandardPc,
            is_immutable: false,
            deployment_priority: "nala".to_string(),
        })
    }

    #[test]
    fn test_self_dependency_is_rejected() {
        let mustfile = mustfile_with(&[("a", &["a"])]);
        assert!(test_executor().resolve_dependencies(&mustfile).is_err());
    }

    #[test]
    fn test_two_task_cycle_is_rejected() {
        let mustfile = mustfile_with(&[("a", &["b"]), ("b", &["a"])]);
        assert!(test_executor().resolve_dependencies(&mustfile).is_err());
    }

    #[test]
    fn test_shared_dependency_is_not_a_cycle() {
        let mustfile = mustfile_with(&[("a", &["b", "c"]), ("b", &["c"]), ("c", &[])]);
        let order = test_executor().resolve_dependencies(&mustfile).unwrap();
        assert_eq!(order, vec!["c".to_string(), "b".to_string(), "a".to_string()]);
    }
}
