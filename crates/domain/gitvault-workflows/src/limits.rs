//! Size limits for workflow files and expressions.

/// Bounds on everything parsed from a workflow file. Inputs above a bound
/// are refused with an error; nothing is truncated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Bytes of workflow source (checked before parsing).
    pub max_bytes: usize,
    /// Nesting of YAML sequences and mappings.
    pub max_depth: usize,
    /// YAML nodes (scalars, sequences, mappings) in one file.
    pub max_nodes: usize,
    /// Jobs in one workflow.
    pub max_jobs: usize,
    /// Jobs one matrix may produce.
    pub max_matrix_jobs: usize,
    /// Steps in one job.
    pub max_steps: usize,
    /// Bytes of one expression.
    pub max_expression_len: usize,
    /// Nesting of one expression (operators, calls, parentheses).
    pub max_expression_depth: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_bytes: 512 * 1024,
            max_depth: 64,
            max_nodes: 100_000,
            max_jobs: 256,
            max_matrix_jobs: 256,
            max_steps: 1_000,
            max_expression_len: 21_000,
            max_expression_depth: 50,
        }
    }
}
