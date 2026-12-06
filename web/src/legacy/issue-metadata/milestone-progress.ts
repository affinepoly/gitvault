/** Percent of closed issues, as the legacy `progressPercentage` field. */
export const milestoneProgress = (m: {open_issues: number; closed_issues: number}) => {
  const total = m.open_issues + m.closed_issues
  return total ? (m.closed_issues / total) * 100 : 0
}
