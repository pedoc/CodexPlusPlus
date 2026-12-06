/**
 * 「日志与诊断」页的数据整理：把诊断日志（每行一条 JSON：timestamp_ms / pid / event / detail）
 * 变成可读的列表行，把诊断报告（一整段 JSON）挑出几项关键信息。纯函数，页面和测试共用。
 */

export type LogTone = "error" | "warn" | "info";

export type LogEntry = {
  /** 原始行在文件里的序号（从 1 开始），用作 key。 */
  index: number;
  timestampMs: number | null;
  pid: number | null;
  /** 事件名，如 manager.save_settings；解析不了的行为空。 */
  event: string;
  tone: LogTone;
  /** 一行摘要：detail 里的简单字段 key=value，长的截断。 */
  summary: string;
  /** 展开后显示的内容：detail 的格式化 JSON；解析不了的行就是原文。 */
  body: string;
  raw: string;
};

const ERROR_PATTERN = /fail|error|panic|crash|denied|refused|exception|崩溃|失败|出错/i;
const WARN_PATTERN = /warn|timeout|timed_out|retry|degrad|fallback|stale|超时|重试|降级/i;
const SUMMARY_LIMIT = 180;

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function scalarText(value: unknown): string | null {
  if (value === null || value === undefined) return null;
  if (typeof value === "string") return value.length > 60 ? `${value.slice(0, 57)}…` : value;
  if (typeof value === "number" || typeof value === "boolean") return String(value);
  if (Array.isArray(value)) return `[${value.length}]`;
  if (isRecord(value)) return "{…}";
  return null;
}

/** detail 的一行摘要：先列简单字段，对象和数组只给个占位，整体截断。 */
export function summarizeDetail(detail: unknown): string {
  if (detail === null || detail === undefined) return "";
  if (!isRecord(detail)) return scalarText(detail) ?? "";
  const parts: string[] = [];
  // 简单字段（字符串、数字、布尔）排前面，结构排后面。
  const entries = Object.entries(detail).sort(([, left], [, right]) => Number(isRecord(left) || Array.isArray(left)) - Number(isRecord(right) || Array.isArray(right)));
  for (const [key, value] of entries) {
    const text = scalarText(value);
    if (text === null) continue;
    parts.push(`${key}=${text}`);
    if (parts.join(" · ").length > SUMMARY_LIMIT) break;
  }
  const joined = parts.join(" · ");
  return joined.length > SUMMARY_LIMIT ? `${joined.slice(0, SUMMARY_LIMIT - 1)}…` : joined;
}

/** 事件名或 detail 里的状态、错误字段像出错就标红，像重试、超时就标黄。 */
export function logTone(event: string, detail: unknown): LogTone {
  const status = isRecord(detail) ? [detail.status, detail.level, detail.result].filter((value) => typeof value === "string").join(" ") : "";
  const hasError = isRecord(detail) && (typeof detail.error === "string" && detail.error.length > 0);
  if (ERROR_PATTERN.test(event) || hasError || /^(failed|error)$/i.test(status.trim())) return "error";
  if (WARN_PATTERN.test(event) || /warn/i.test(status)) return "warn";
  return "info";
}

export function parseLogLine(raw: string, index: number): LogEntry {
  const line = raw.trim();
  if (line.startsWith("{")) {
    try {
      const record = JSON.parse(line) as unknown;
      if (isRecord(record) && typeof record.event === "string") {
        const detail = record.detail;
        return {
          index,
          timestampMs: typeof record.timestamp_ms === "number" ? record.timestamp_ms : null,
          pid: typeof record.pid === "number" ? record.pid : null,
          event: record.event,
          tone: logTone(record.event, detail),
          summary: summarizeDetail(detail),
          body: detail === undefined ? "" : JSON.stringify(detail, null, 2),
          raw,
        };
      }
    } catch {
      // 半行（截断时的第一行）或别的格式：按原文显示。
    }
  }
  return { index, timestampMs: null, pid: null, event: "", tone: ERROR_PATTERN.test(line) ? "error" : "info", summary: line, body: line, raw };
}

/**
 * 整个日志文本 → 列表，最新的在前。空行跳过。
 * `truncated`：后端只读了文件末尾，第一行多半是被截断的半行（`ount":0,…`）；解析不了就丢掉，不当成一条日志显示。
 */
export function parseLogText(text: string, truncated = false): LogEntry[] {
  const entries: LogEntry[] = [];
  text.split(/\r?\n/).forEach((line, index) => {
    if (line.trim()) entries.push(parseLogLine(line, index + 1));
  });
  if (truncated && entries.length > 1 && !entries[0].event) entries.shift();
  return entries.reverse();
}

export function filterLogEntries(entries: LogEntry[], query: string, errorsOnly: boolean): LogEntry[] {
  const needle = query.trim().toLowerCase();
  return entries.filter((entry) => {
    if (errorsOnly && entry.tone !== "error") return false;
    return !needle || entry.raw.toLowerCase().includes(needle);
  });
}

/** 时间显示：当天只显示时分秒，否则带月日。 */
export function formatLogTime(timestampMs: number | null, now = Date.now()): string {
  if (timestampMs === null || !Number.isFinite(timestampMs)) return "";
  const date = new Date(timestampMs);
  const today = new Date(now);
  const pad = (value: number) => String(value).padStart(2, "0");
  const time = `${pad(date.getHours())}:${pad(date.getMinutes())}:${pad(date.getSeconds())}`;
  const sameDay = date.getFullYear() === today.getFullYear() && date.getMonth() === today.getMonth() && date.getDate() === today.getDate();
  return sameDay ? time : `${pad(date.getMonth() + 1)}-${pad(date.getDate())} ${time}`;
}
