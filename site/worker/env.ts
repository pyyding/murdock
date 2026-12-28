export interface Env {
  DB: D1Database;
  REPORT_LIMIT: RateLimit;
  LOGIN_LIMIT: RateLimit;
  REPORTS_KEY?: string;
  ADMIN_SECRET?: string;
}
