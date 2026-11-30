// One conversation per space: Chat (everyday assistant) and Cowork (coding assistant).
import { api, type AgentEvent } from "./api";

export type Msg = {
  role: "user" | "assistant" | "tool" | "note";
  text: string;
  ok?: boolean;
  name?: string;
  args?: unknown;
};

// Hide <tool>...</tool> protocol text from the chat and from the voice.
export const clean = (t: string) =>
  t.replace(/<tool>[\s\S]*?<\/tool>/g, "").replace(/<tool>[\s\S]*$/, "").trim();

export class Session {
  messages = $state<Msg[]>([]);
  busy = $state(false);
  cur: number | null = null; // index of the assistant message being streamed
  hooks: { start?: () => void; token?: () => void; final?: () => void } = {};
  onTool?: (name: string, args: unknown, ok: boolean) => void;

  constructor(public coding: boolean) {}

  handle(ev: AgentEvent) {
    switch (ev.type) {
      case "token":
        if (this.cur === null) {
          this.messages.push({ role: "assistant", text: "" });
          this.cur = this.messages.length - 1;
          this.hooks.start?.();
        }
        this.messages[this.cur].text += ev.text;
        this.hooks.token?.();
        break;
      case "tool_call":
        this.hooks.final?.();
        this.cur = null;
        this.messages.push({ role: "tool", name: ev.name, args: ev.args, text: JSON.stringify(ev.args) });
        break;
      case "tool_result": {
        this.cur = null;
        const i = this.messages.findLastIndex((m) => m.role === "tool" && m.ok === undefined);
        if (i >= 0) {
          this.messages[i].ok = ev.ok;
          this.messages[i].text = ev.output;
          this.onTool?.(ev.name, this.messages[i].args, ev.ok);
        } else {
          this.messages.push({ role: "tool", name: ev.name, ok: ev.ok, text: ev.output });
        }
        break;
      }
      case "status":
        this.messages.push({ role: "note", text: ev.text });
        break;
      case "done":
        this.hooks.final?.();
        this.cur = null;
        break;
      case "error":
        this.cur = null;
        this.messages.push({ role: "note", text: ev.message, ok: false });
        break;
    }
  }

  /** Send a message. `display` is what appears in the chat (it can differ from what is sent). */
  async send(text: string, display = text) {
    if (this.busy || !text.trim()) return;
    runner = this;
    this.busy = true;
    this.cur = null;
    this.messages.push({ role: "user", text: display });
    try {
      await api.send(text, this.coding);
    } catch (e) {
      this.messages.push({ role: "note", text: String(e), ok: false });
    } finally {
      this.busy = false;
      this.cur = null;
      runner = null;
    }
  }

  async clear() {
    await api.clear(this.coding);
    this.messages = [];
    this.cur = null;
  }
}

export const chat = new Session(false);
export const code = new Session(true);

// Only one run happens at a time (saves memory), so events go to whoever started it.
let runner: Session | null = null;
export const currentRun = () => runner;
