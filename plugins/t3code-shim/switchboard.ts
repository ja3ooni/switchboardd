// Zero-dependency TypeScript pre-turn advisory shim for T3 Code / Node 20+.
// Fails open cleanly if switchboardd is unreachable or times out.

export type TurnKind = "user_turn" | "tool_continuation" | "error_retry";

export interface SwitchboardAdvice {
  provider?: string;
  model: string | null;
  tier?: "fast" | "balanced" | "deep";
  effort?: "low" | "medium" | "high";
  confidence?: number;
  abstained: boolean;
  escalated?: boolean;
  shadow_mode?: boolean;
  reason: string;
}

export interface RouteOptions {
  sessionId: string;
  provider: "gemini" | "codex" | "claude";
  turnKind: TurnKind;
  taskText: string;
  userPin?: "fast" | "balanced" | "deep" | null;
  retryCount?: number;
  providerUnavailable?: boolean;
  daemonUrl?: string;
  token?: string;
  timeoutMs?: number;
}

export async function adviseModel(opts: RouteOptions): Promise<SwitchboardAdvice> {
  const url = `${(opts.daemonUrl ?? "http://127.0.0.1:4720").replace(/\/$/, "")}/v1/route`;
  const token = opts.token ?? process.env.SWITCHBOARD_TOKEN ?? "";
  const timeoutMs = opts.timeoutMs ?? 300;

  try {
    const resp = await fetch(url, {
      method: "POST",
      headers: {
        "Content-Type": "application/json",
        ...(token ? { Authorization: `Bearer ${token}` } : {}),
      },
      body: JSON.stringify({
        session_id: opts.sessionId,
        provider: opts.provider,
        turn_kind: opts.turnKind,
        task_text: opts.taskText,
        user_pin: opts.userPin ?? null,
        retry_count: opts.retryCount ?? 0,
        provider_unavailable: opts.providerUnavailable ?? false,
      }),
      signal: AbortSignal.timeout(timeoutMs),
    });

    if (!resp.ok) {
      return { model: null, abstained: true, reason: `http_${resp.status}` };
    }
    return (await resp.json()) as SwitchboardAdvice;
  } catch {
    return { model: null, abstained: true, reason: "daemon_unreachable" };
  }
}
