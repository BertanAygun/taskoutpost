import type { components } from "./api-schema";

export type User = components["schemas"]["User"];
export type Me = components["schemas"]["Me"];
export type Status = components["schemas"]["Status"];
export type NativeRequest = components["schemas"]["NativeRequest"];
export type Recurrence = components["schemas"]["Recurrence"];
export type Preview = components["schemas"]["Preview"];
export type NewDefinition = components["schemas"]["NewDefinition"];
export type Created = components["schemas"]["Created"];
export type Occurrence = components["schemas"]["Occurrence"];
export type OccurrenceList = components["schemas"]["OccurrenceList"];
export type Completion = components["schemas"]["Completion"];
export type TagList = components["schemas"]["TagList"];
export type TagSummary = TagList["items"][number];

export class ApiError extends Error {
  constructor(
    public status: number,
    message: string,
    public code = "",
  ) {
    super(message);
  }
}

export async function request<T>(
  path: string,
  options: {
    method?: string;
    body?: unknown;
    csrf?: string;
    headers?: Record<string, string>;
  } = {},
): Promise<T> {
  const headers: Record<string, string> = { ...options.headers };
  if (options.body !== undefined) headers["Content-Type"] = "application/json";
  if (options.csrf) headers["X-CSRF-Token"] = options.csrf;
  const response = await fetch(path, {
    method: options.method ?? "GET",
    credentials: "same-origin",
    headers,
    body: options.body === undefined ? undefined : JSON.stringify(options.body),
  });
  if (!response.ok) {
    let message = `Request failed (${response.status}). Please try again.`;
    let code = "";
    try {
      const error: { error?: string; code?: string } = await response.json();
      if (error.error) message = error.error;
      if (error.code) code = error.code;
    } catch {
      // Non-JSON errors may come from the reverse proxy.
    }
    throw new ApiError(response.status, message, code);
  }
  if (response.status === 204) return undefined as T;
  return response.json() as Promise<T>;
}

export function errorMessage(error: unknown): string {
  return error instanceof Error
    ? error.message
    : "Something went wrong. Please try again.";
}

export function recurrenceLabel(recurrence: Recurrence): string {
  const { count, unit } = recurrence.interval;
  const period = count === 1 ? unit : `${count} ${unit}s`;
  return recurrence.mode === "fixed"
    ? `Every ${period}`
    : `Every! ${period} (after completion)`;
}

export function browserTimezone(): string {
  return Intl.DateTimeFormat().resolvedOptions().timeZone;
}
