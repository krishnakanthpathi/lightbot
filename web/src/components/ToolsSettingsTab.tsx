import {
  ChevronDown,
  Plus,
  RefreshCw,
  Server,
  Trash2,
  Wrench,
} from 'lucide-react';
import { useEffect, useMemo, useState } from 'react';
import {
  type BuiltinToolView,
  type McpRefreshResult,
  type McpServerConfigPayload,
  type McpServerView,
  PERMISSION_PRESETS,
  type PermissionPreset,
  type ToolsPatch,
  type ToolsStateResponse,
} from '../types/config';
import { SwitchControl } from './SwitchControl';

interface ToolsSettingsTabProps {
  toolsState: ToolsStateResponse | null;
  loading: boolean;
  saving: boolean;
  error: string | null;
  onRefreshAll: () => Promise<void>;
  onUpdateTools: (patch: ToolsPatch) => Promise<ToolsStateResponse>;
  onRefreshMcp: (target: {
    id?: string;
    server?: McpServerConfigPayload;
  }) => Promise<McpRefreshResult>;
}

function parseKeyValueLines(raw: string): Record<string, string> {
  const out: Record<string, string> = {};
  for (const line of raw.split('\n')) {
    const trimmed = line.trim();
    if (!trimmed || trimmed.startsWith('#')) continue;
    const eqIdx = trimmed.indexOf('=');
    const colonIdx = trimmed.indexOf(':');
    const sepIdx =
      eqIdx >= 0 && (colonIdx < 0 || eqIdx < colonIdx) ? eqIdx : colonIdx;
    if (sepIdx <= 0) continue;
    const key = trimmed.slice(0, sepIdx).trim();
    const val = trimmed.slice(sepIdx + 1).trim();
    if (key) out[key] = val;
  }
  return out;
}

function splitArgs(raw: string): string[] {
  return raw
    .trim()
    .split(/\s+/)
    .map((s) => s.trim())
    .filter(Boolean);
}

function toPayload(srv: McpServerView): McpServerConfigPayload {
  return {
    id: srv.id,
    name: srv.name,
    transport: srv.transport,
    enabled: srv.enabled,
    command: srv.command,
    args: srv.args,
    env: srv.env,
    url: srv.url,
    headers: srv.headers,
    tool_enabled: srv.tool_enabled,
  };
}

function toStringRecord(raw: unknown): Record<string, string> {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return {};
  const out: Record<string, string> = {};
  for (const [k, v] of Object.entries(raw)) {
    const key = k.trim();
    if (!key) continue;
    if (typeof v === 'string' || typeof v === 'number' || typeof v === 'boolean') {
      out[key] = String(v);
    }
  }
  return out;
}

function normalizeServerSpec(
  defaultName: string,
  spec: Record<string, unknown>,
): McpServerConfigPayload {
  const name =
    (typeof spec.name === 'string' && spec.name.trim()) || defaultName.trim();
  if (!name) {
    throw new Error('MCP server name cannot be empty.');
  }
  const rawUrl =
    (typeof spec.url === 'string' && spec.url.trim()) ||
    (typeof spec.serverUrl === 'string' && spec.serverUrl.trim()) ||
    (typeof spec.httpUrl === 'string' && spec.httpUrl.trim()) ||
    '';
  const rawCmd = typeof spec.command === 'string' ? spec.command.trim() : '';
  const rawTransport = String(spec.transport ?? spec.type ?? '')
    .trim()
    .toLowerCase();
  const transport =
    rawTransport === 'http' ||
    rawTransport === 'sse' ||
    rawTransport === 'streamable-http' ||
    (!rawCmd && rawUrl)
      ? 'http'
      : 'stdio';

  const args = Array.isArray(spec.args)
    ? spec.args.map((a) => String(a).trim()).filter(Boolean)
    : typeof spec.args === 'string'
      ? splitArgs(spec.args)
      : [];

  if (transport === 'http' && !rawUrl) {
    throw new Error(`HTTP MCP server "${name}" requires a "url".`);
  }
  if (transport === 'stdio' && !rawCmd) {
    throw new Error(`Stdio MCP server "${name}" requires a "command" (or provide "url").`);
  }

  return {
    id: '',
    name,
    transport,
    enabled: typeof spec.enabled === 'boolean' ? spec.enabled : true,
    command: transport === 'stdio' ? rawCmd : '',
    args: transport === 'stdio' ? args : [],
    env: transport === 'stdio' ? toStringRecord(spec.env) : {},
    url: transport === 'http' ? rawUrl : '',
    headers: transport === 'http' ? toStringRecord(spec.headers) : {},
    tool_enabled: {},
  };
}

function parseMcpServersJson(raw: string): McpServerConfigPayload[] {
  const trimmed = raw.trim();
  if (!trimmed) return [];
  const parsed = JSON.parse(trimmed) as unknown;
  if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
    throw new Error('Paste a JSON object such as { "mcpServers": { ... } }.');
  }
  const obj = parsed as Record<string, unknown>;
  const mapBlock = obj.mcpServers ?? obj.mcp_servers;
  if (mapBlock && typeof mapBlock === 'object' && !Array.isArray(mapBlock)) {
    const entries = Object.entries(mapBlock as Record<string, unknown>);
    if (entries.length === 0) {
      throw new Error('"mcpServers" object is empty.');
    }
    return entries.map(([name, spec]) => {
      if (!spec || typeof spec !== 'object' || Array.isArray(spec)) {
        throw new Error(`Invalid server config for "${name}".`);
      }
      return normalizeServerSpec(name, spec as Record<string, unknown>);
    });
  }

  if (typeof obj.name === 'string' && obj.name.trim()) {
    return [normalizeServerSpec(obj.name, obj)];
  }

  const entries = Object.entries(obj).filter(
    ([, val]) => Boolean(val && typeof val === 'object' && !Array.isArray(val)),
  );
  if (entries.length > 0 && entries.length === Object.keys(obj).length) {
    return entries.map(([name, spec]) =>
      normalizeServerSpec(name, spec as Record<string, unknown>),
    );
  }

  throw new Error('Expected { "mcpServers": { "name": { "command": ... } } }.');
}

function slugifyId(raw: string): string {
  return (
    raw
      .trim()
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, '_')
      .replace(/^_+|_+$/g, '') || 'mcp_server'
  );
}

export function ToolsSettingsTab({
  toolsState,
  loading,
  saving,
  error,
  onRefreshAll,
  onUpdateTools,
  onRefreshMcp,
}: ToolsSettingsTabProps) {
  const [workspaceInput, setWorkspaceInput] = useState('');
  const [notice, setNotice] = useState<string | null>(null);
  const [localError, setLocalError] = useState<string | null>(null);
  const [refreshingId, setRefreshingId] = useState<string | null>(null);

  const [addOpen, setAddOpen] = useState(false);
  const [addMode, setAddMode] = useState<'form' | 'json'>('json');
  const [mcpJsonInput, setMcpJsonInput] = useState('');
  const [mcpName, setMcpName] = useState('');
  const [mcpTransport, setMcpTransport] = useState<'stdio' | 'http'>('stdio');
  const [mcpCommand, setMcpCommand] = useState('');
  const [mcpArgs, setMcpArgs] = useState('');
  const [mcpEnv, setMcpEnv] = useState('');
  const [mcpUrl, setMcpUrl] = useState('');
  const [mcpHeaders, setMcpHeaders] = useState('');
  const [addingServer, setAddingServer] = useState(false);

  const jsonPreview = useMemo(() => {
    if (!mcpJsonInput.trim()) return { servers: [] as McpServerConfigPayload[], error: null as string | null };
    try {
      return { servers: parseMcpServersJson(mcpJsonInput), error: null as string | null };
    } catch (err) {
      return {
        servers: [] as McpServerConfigPayload[],
        error: err instanceof Error ? err.message : 'Invalid MCP JSON',
      };
    }
  }, [mcpJsonInput]);

  useEffect(() => {
    if (toolsState) {
      setWorkspaceInput(toolsState.config.workspace_root);
    }
  }, [toolsState]);

  const showSaved = (msg: string) => {
    setLocalError(null);
    setNotice(msg);
    window.setTimeout(() => setNotice(null), 2000);
  };

  const categories = useMemo(() => {
    if (!toolsState) return [];
    const grouped = new Map<string, BuiltinToolView[]>();
    for (const tool of toolsState.builtins) {
      const list = grouped.get(tool.category) ?? [];
      list.push(tool);
      grouped.set(tool.category, list);
    }
    return Array.from(grouped.entries());
  }, [toolsState]);

  if (loading && !toolsState) {
    return (
      <div className="text-xs py-6" style={{ color: 'var(--text-muted)' }}>
        Loading tools configuration…
      </div>
    );
  }

  if (!toolsState) {
    return (
      <div className="space-y-3">
        <div
          role="alert"
          className="px-3.5 py-2.5 rounded-lg border text-xs"
          style={{
            borderColor: 'var(--status-error)',
            color: 'var(--status-error)',
          }}
        >
          {error || 'Tools configuration unavailable.'}
        </div>
        <button
          type="button"
          onClick={() => void onRefreshAll()}
          className="px-3 py-1.5 rounded-lg border text-xs cursor-pointer"
          style={{
            backgroundColor: 'var(--bg-elevated)',
            borderColor: 'var(--border-strong)',
          }}
        >
          Retry
        </button>
      </div>
    );
  }

  const { config, builtins, mcp_servers: mcpServers } = toolsState;
  const enabledBuiltinsCount = builtins.filter((b) => b.enabled).length;

  const patchAndNotify = async (patch: ToolsPatch, label: string) => {
    try {
      await onUpdateTools(patch);
      showSaved(label);
    } catch (err) {
      setLocalError(err instanceof Error ? err.message : 'Update failed');
    }
  };

  const toggleCategory = async (items: BuiltinToolView[], nextVal: boolean) => {
    const map: Record<string, boolean> = {};
    for (const item of items) {
      map[item.name] = nextVal;
    }
    await patchAndNotify(
      { builtin_enabled: map },
      `${nextVal ? 'Enabled' : 'Disabled'} ${items[0]?.category ?? 'group'} tools`,
    );
  };

  const toggleMcpServer = async (srv: McpServerView, nextEnabled: boolean) => {
    const nextServers = mcpServers.map((s) =>
      s.id === srv.id ? { ...toPayload(s), enabled: nextEnabled } : toPayload(s),
    );
    await patchAndNotify(
      { mcp_servers: nextServers },
      `${srv.name || srv.id} ${nextEnabled ? 'enabled' : 'disabled'}`,
    );
  };

  const toggleMcpTool = async (
    srv: McpServerView,
    toolName: string,
    nextEnabled: boolean,
  ) => {
    const nextServers = mcpServers.map((s) => {
      if (s.id !== srv.id) return toPayload(s);
      return {
        ...toPayload(s),
        tool_enabled: {
          ...s.tool_enabled,
          [toolName]: nextEnabled,
        },
      };
    });
    await patchAndNotify(
      { mcp_servers: nextServers },
      `${toolName} ${nextEnabled ? 'enabled' : 'disabled'}`,
    );
  };

  const handleRefreshOne = async (srv: McpServerView) => {
    setRefreshingId(srv.id);
    setLocalError(null);
    try {
      const res = await onRefreshMcp({ id: srv.id });
      if (res.error) {
        setLocalError(`${srv.name || srv.id}: ${res.error}`);
      } else {
        showSaved(`Loaded ${res.tools.length} tools from ${srv.name || srv.id}`);
      }
    } catch (err) {
      setLocalError(err instanceof Error ? err.message : 'MCP refresh failed');
    } finally {
      setRefreshingId(null);
    }
  };

  const handleDeleteServer = async (srv: McpServerView) => {
    const nextServers = mcpServers
      .filter((s) => s.id !== srv.id)
      .map(toPayload);
    await patchAndNotify(
      { mcp_servers: nextServers },
      `Removed ${srv.name || srv.id}`,
    );
  };

  const handleAddServer = async () => {
    let incoming: McpServerConfigPayload[] = [];
    if (addMode === 'json') {
      if (!mcpJsonInput.trim()) {
        setLocalError('Paste an mcpServers JSON config.');
        return;
      }
      if (jsonPreview.error || jsonPreview.servers.length === 0) {
        setLocalError(jsonPreview.error || 'No MCP servers found in JSON.');
        return;
      }
      incoming = jsonPreview.servers;
    } else {
      const cleanName = mcpName.trim();
      if (!cleanName) {
        setLocalError('Enter a server name.');
        return;
      }
      if (mcpTransport === 'stdio' && !mcpCommand.trim()) {
        setLocalError('Enter a command for the stdio MCP server.');
        return;
      }
      if (mcpTransport === 'http' && !mcpUrl.trim()) {
        setLocalError('Enter an HTTP endpoint URL for the MCP server.');
        return;
      }
      incoming = [
        {
          id: '',
          name: cleanName,
          transport: mcpTransport,
          enabled: true,
          command: mcpTransport === 'stdio' ? mcpCommand.trim() : '',
          args: mcpTransport === 'stdio' ? splitArgs(mcpArgs) : [],
          env: mcpTransport === 'stdio' ? parseKeyValueLines(mcpEnv) : {},
          url: mcpTransport === 'http' ? mcpUrl.trim() : '',
          headers: mcpTransport === 'http' ? parseKeyValueLines(mcpHeaders) : {},
          tool_enabled: {},
        },
      ];
    }

    setAddingServer(true);
    setLocalError(null);

    const merged = mcpServers.map(toPayload);
    const targetIds: string[] = [];
    for (const item of incoming) {
      const nextId = slugifyId(item.name);
      targetIds.push(nextId);
      const existingIdx = merged.findIndex((s) => s.id === nextId);
      if (existingIdx >= 0) {
        merged[existingIdx] = {
          ...item,
          id: nextId,
          tool_enabled: merged[existingIdx].tool_enabled,
        };
      } else {
        merged.push({ ...item, id: nextId });
      }
    }

    try {
      await onUpdateTools({ mcp_servers: merged });
      const connectErrors: string[] = [];
      let totalTools = 0;
      for (const id of targetIds) {
        const res = await onRefreshMcp({ id });
        if (res.error) {
          connectErrors.push(`${id}: ${res.error}`);
        } else {
          totalTools += res.tools.length;
        }
      }
      setMcpJsonInput('');
      setMcpName('');
      setMcpCommand('');
      setMcpArgs('');
      setMcpEnv('');
      setMcpUrl('');
      setMcpHeaders('');
      setAddOpen(false);
      if (connectErrors.length > 0) {
        setLocalError(connectErrors.join(' | '));
      } else {
        showSaved(
          incoming.length === 1
            ? `Added "${incoming[0].name}" (${totalTools} tools)`
            : `Added ${incoming.length} MCP servers (${totalTools} tools)`,
        );
      }
    } catch (err) {
      setLocalError(err instanceof Error ? err.message : 'Failed adding MCP server');
    } finally {
      setAddingServer(false);
    }
  };

  return (
    <div className="space-y-6">
      {(localError || error) && (
        <div
          role="alert"
          className="px-3.5 py-2.5 rounded-lg border text-xs"
          style={{
            borderColor: 'var(--status-error)',
            color: 'var(--status-error)',
          }}
        >
          {localError || error}
        </div>
      )}

      {notice && (
        <div
          role="status"
          className="px-3.5 py-2 rounded-lg border text-xs"
          style={{
            backgroundColor: 'var(--bg-elevated)',
            borderColor: 'var(--border-strong)',
            color: 'var(--status-success)',
          }}
        >
          {notice}
        </div>
      )}

      {/* Master Tool Execution Controls */}
      <section className="space-y-2">
        <div className="flex items-center justify-between gap-2">
          <h2 className="text-xs font-semibold m-0" style={{ color: 'var(--text-primary)' }}>
            Tool Runtime
          </h2>
          <span className="text-[11px]" style={{ color: 'var(--text-muted)' }}>
            {config.enabled
              ? `${enabledBuiltinsCount}/${builtins.length} prebuilt active`
              : 'All tools off'}
          </span>
        </div>

        <div
          className="rounded-xl border divide-y"
          style={{
            backgroundColor: 'var(--bg-elevated)',
            borderColor: 'var(--border-subtle)',
          }}
        >
          <div
            className="flex items-center justify-between gap-4 px-4 py-3"
            style={{ borderColor: 'var(--border-subtle)' }}
          >
            <div>
              <label htmlFor="tools-master-toggle" className="text-sm font-medium">
                Enable tools
              </label>
              <p className="text-xs m-0 mt-0.5" style={{ color: 'var(--text-muted)' }}>
                Allow active models to call enabled prebuilt and MCP tools.
              </p>
            </div>
            <SwitchControl
              id="tools-master-toggle"
              checked={config.enabled}
              disabled={saving}
              onChange={(checked) =>
                void patchAndNotify(
                  { enabled: checked },
                  checked ? 'Tools enabled' : 'Tools disabled',
                )
              }
            />
          </div>

          <div
            className="flex flex-wrap items-center justify-between gap-4 px-4 py-3"
            style={{ borderColor: 'var(--border-subtle)' }}
          >
            <div>
              <label htmlFor="tools-permission-preset" className="text-sm font-medium">
                Permission preset
              </label>
              <p className="text-xs m-0 mt-0.5" style={{ color: 'var(--text-muted)' }}>
                Controls when tools ask approval (`ask_question` always waits for your choice).
              </p>
            </div>
            <select
              id="tools-permission-preset"
              value={config.permission_preset}
              disabled={saving || !config.enabled}
              onChange={(e) => {
                const next = e.target.value as PermissionPreset;
                const label = PERMISSION_PRESETS.find((p) => p.value === next)?.label ?? next;
                void patchAndNotify(
                  { permission_preset: next },
                  `Permission preset: ${label}`,
                );
              }}
              className="px-3 py-1.5 rounded-lg border text-xs font-medium cursor-pointer min-h-[32px]"
              style={{
                backgroundColor: 'var(--bg-surface)',
                borderColor: 'var(--border-strong)',
                color: 'var(--text-primary)',
              }}
            >
              {PERMISSION_PRESETS.map((p) => (
                <option key={p.value} value={p.value}>
                  {p.label} — {p.description}
                </option>
              ))}
            </select>
          </div>

          <div
            className="flex flex-wrap items-center justify-between gap-3 px-4 py-3"
            style={{ borderColor: 'var(--border-subtle)' }}
          >
            <div className="min-w-0 flex-1">
              <label htmlFor="tools-workspace-input" className="text-sm font-medium block">
                Workspace directory
              </label>
              <p className="text-xs m-0 mt-0.5 truncate" style={{ color: 'var(--text-muted)' }}>
                Active root: <span className="font-mono">{config.effective_workspace_root}</span>
              </p>
            </div>
            <div className="flex items-center gap-2 w-full sm:w-auto">
              <input
                id="tools-workspace-input"
                type="text"
                value={workspaceInput}
                onChange={(e) => setWorkspaceInput(e.target.value)}
                placeholder={config.effective_workspace_root}
                className="flex-1 sm:w-64 px-2.5 py-1.5 rounded-lg border text-xs font-mono"
                style={{
                  backgroundColor: 'var(--bg-surface)',
                  borderColor: 'var(--border-strong)',
                  color: 'var(--text-primary)',
                }}
              />
              <button
                type="button"
                disabled={saving}
                onClick={() =>
                  void patchAndNotify(
                    { workspace_root: workspaceInput },
                    'Workspace directory saved',
                  )
                }
                className="px-3 py-1.5 rounded-lg text-xs font-medium border cursor-pointer min-h-[30px]"
                style={{
                  backgroundColor: 'var(--bg-surface)',
                  borderColor: 'var(--border-strong)',
                  color: 'var(--text-primary)',
                }}
              >
                Save
              </button>
            </div>
          </div>

          <div
            className="flex items-center justify-between gap-4 px-4 py-3"
            style={{ borderColor: 'var(--border-subtle)' }}
          >
            <label htmlFor="tools-max-steps" className="text-sm font-medium">
              Max tool steps per turn
            </label>
            <select
              id="tools-max-steps"
              value={String(config.max_steps)}
              onChange={(e) =>
                void patchAndNotify(
                  { max_steps: Number(e.target.value) },
                  `Max steps set to ${e.target.value}`,
                )
              }
              className="px-3 py-1.5 rounded-lg border text-xs min-h-[32px] min-w-[100px]"
              style={{
                backgroundColor: 'var(--bg-surface)',
                borderColor: 'var(--border-strong)',
                color: 'var(--text-primary)',
              }}
            >
              {[4, 8, 12, 16].map((n) => (
                <option key={n} value={String(n)}>
                  {n} steps
                </option>
              ))}
            </select>
          </div>
        </div>
      </section>

      {/* Prebuilt Tools Grouped by Category */}
      <section className="space-y-3">
        <div className="flex items-center justify-between gap-2">
          <h2 className="text-xs font-semibold m-0 flex items-center gap-1.5" style={{ color: 'var(--text-primary)' }}>
            <Wrench className="w-3.5 h-3.5" aria-hidden="true" />
            <span>Prebuilt Tools</span>
          </h2>
          <span className="text-[11px]" style={{ color: 'var(--text-muted)' }}>
            Toggle each group or single tool
          </span>
        </div>

        <div className="space-y-3">
          {categories.map(([category, items]) => {
            const onCount = items.filter((i) => i.enabled).length;
            const allOn = onCount === items.length;
            const groupSwitchId = `tools-group-${category.toLowerCase()}`;

            return (
              <div
                key={category}
                className="rounded-xl border overflow-hidden"
                style={{
                  backgroundColor: 'var(--bg-elevated)',
                  borderColor: 'var(--border-subtle)',
                }}
              >
                <div
                  className="flex items-center justify-between gap-3 px-4 py-2.5 border-b"
                  style={{ borderColor: 'var(--border-subtle)' }}
                >
                  <div className="flex items-center gap-2">
                    <label
                      htmlFor={groupSwitchId}
                      className="text-xs font-semibold cursor-pointer"
                    >
                      {category}
                    </label>
                    <span className="text-[11px]" style={{ color: 'var(--text-muted)' }}>
                      {onCount}/{items.length} on
                    </span>
                  </div>
                  <SwitchControl
                    id={groupSwitchId}
                    checked={allOn}
                    disabled={saving || !config.enabled}
                    ariaLabel={`Toggle all ${category} tools`}
                    onChange={(checked) => void toggleCategory(items, checked)}
                  />
                </div>

                <div className="divide-y" style={{ borderColor: 'var(--border-subtle)' }}>
                  {items.map((tool) => {
                    const switchId = `builtin-tool-${tool.name}`;
                    return (
                      <div
                        key={tool.name}
                        className="flex items-center justify-between gap-4 px-4 py-2.5"
                        style={{ borderColor: 'var(--border-subtle)' }}
                      >
                        <div className="min-w-0">
                          <div className="flex items-center gap-2 flex-wrap">
                            <label
                              htmlFor={switchId}
                              className="text-xs font-mono font-medium cursor-pointer"
                              style={{ color: 'var(--text-primary)' }}
                            >
                              {tool.name}
                            </label>
                            {tool.mutating && (
                              <span
                                className="text-[10px] px-1.5 py-0.5 rounded border"
                                style={{
                                  borderColor: 'var(--border-strong)',
                                  color: 'var(--text-muted)',
                                }}
                              >
                                mutating
                              </span>
                            )}
                          </div>
                          <p
                            className="text-xs m-0 mt-0.5"
                            style={{ color: 'var(--text-muted)' }}
                          >
                            {tool.description}
                          </p>
                        </div>

                        <SwitchControl
                          id={switchId}
                          checked={tool.enabled}
                          disabled={saving || !config.enabled}
                          onChange={(checked) =>
                            void patchAndNotify(
                              { builtin_enabled: { [tool.name]: checked } },
                              `${tool.name} ${checked ? 'enabled' : 'disabled'}`,
                            )
                          }
                        />
                      </div>
                    );
                  })}
                </div>
              </div>
            );
          })}
        </div>
      </section>

      {/* MCP Servers Section */}
      <section className="space-y-3">
        <div className="flex items-center justify-between gap-2">
          <h2 className="text-xs font-semibold m-0 flex items-center gap-1.5" style={{ color: 'var(--text-primary)' }}>
            <Server className="w-3.5 h-3.5" aria-hidden="true" />
            <span>MCP Servers</span>
          </h2>
          <button
            type="button"
            onClick={() => setAddOpen((v) => !v)}
            className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-lg border text-xs font-medium cursor-pointer min-h-[28px]"
            style={{
              backgroundColor: 'var(--bg-elevated)',
              borderColor: 'var(--border-strong)',
              color: 'var(--text-primary)',
            }}
          >
            <Plus className="w-3.5 h-3.5" aria-hidden="true" />
            <span>{addOpen ? 'Cancel' : 'Add MCP Server'}</span>
          </button>
        </div>

        {addOpen && (
          <div
            className="rounded-xl border p-4 space-y-3"
            style={{
              backgroundColor: 'var(--bg-elevated)',
              borderColor: 'var(--border-strong)',
            }}
          >
            <div className="flex items-center justify-between gap-3 flex-wrap">
              <div
                className="inline-flex rounded-lg p-0.5 border"
                style={{
                  backgroundColor: 'var(--bg-surface)',
                  borderColor: 'var(--border-subtle)',
                }}
              >
                {([
                  ['json', 'Paste JSON'],
                  ['form', 'Form'],
                ] as const).map(([mode, label]) => {
                  const active = addMode === mode;
                  return (
                    <button
                      key={mode}
                      type="button"
                      aria-pressed={active}
                      onClick={() => {
                        setAddMode(mode);
                        setLocalError(null);
                      }}
                      className="px-3 py-1 rounded-md text-xs font-medium cursor-pointer min-h-[26px]"
                      style={{
                        backgroundColor: active ? 'var(--bg-elevated)' : 'transparent',
                        color: active ? 'var(--text-primary)' : 'var(--text-muted)',
                      }}
                    >
                      {label}
                    </button>
                  );
                })}
              </div>

              {addingServer && (
                <span className="text-[11px]" style={{ color: 'var(--text-muted)' }}>
                  First-time uvx / npx installs may take up to 2 minutes…
                </span>
              )}
            </div>

            {addMode === 'json' ? (
              <div className="space-y-2">
                <label htmlFor="mcp-add-json" className="text-xs font-medium block">
                  Paste standard MCP config JSON (<code className="font-mono">mcpServers</code>)
                </label>
                <textarea
                  id="mcp-add-json"
                  rows={8}
                  value={mcpJsonInput}
                  onChange={(e) => setMcpJsonInput(e.target.value)}
                  placeholder={`{\n  "mcpServers": {\n    "native-assistant-mcp": {\n      "command": "uvx",\n      "args": ["--from", "git+https://github.com/...", "native-assistant-mcp"]\n    }\n  }\n}`}
                  className="w-full px-3 py-2 rounded-lg border text-xs font-mono leading-relaxed"
                  style={{
                    backgroundColor: 'var(--bg-surface)',
                    borderColor: 'var(--border-strong)',
                    color: 'var(--text-primary)',
                  }}
                />
                {mcpJsonInput.trim() && (
                  <div
                    className="text-[11px]"
                    style={{
                      color: jsonPreview.error
                        ? 'var(--status-error)'
                        : 'var(--status-success)',
                    }}
                  >
                    {jsonPreview.error
                      ? jsonPreview.error
                      : `Ready to import ${jsonPreview.servers.length} ${jsonPreview.servers.length === 1 ? 'server' : 'servers'}: ${jsonPreview.servers
                          .map((s) =>
                            s.transport === 'http'
                              ? `${s.name} (http)`
                              : `${s.name} (${s.command})`,
                          )
                          .join(', ')}`}
                  </div>
                )}
              </div>
            ) : (
              <>
                <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
              <div>
                <label htmlFor="mcp-add-name" className="text-xs font-medium block mb-1">
                  Server name
                </label>
                <input
                  id="mcp-add-name"
                  type="text"
                  value={mcpName}
                  onChange={(e) => setMcpName(e.target.value)}
                  placeholder="e.g. LightMem or GitHub"
                  className="w-full px-3 py-1.5 rounded-lg border text-xs"
                  style={{
                    backgroundColor: 'var(--bg-surface)',
                    borderColor: 'var(--border-strong)',
                    color: 'var(--text-primary)',
                  }}
                />
              </div>

              <div>
                <div className="text-xs font-medium mb-1">Transport</div>
                <div
                  className="inline-flex rounded-lg p-0.5 border"
                  style={{
                    backgroundColor: 'var(--bg-surface)',
                    borderColor: 'var(--border-subtle)',
                  }}
                >
                  {(['stdio', 'http'] as const).map((t) => {
                    const active = mcpTransport === t;
                    return (
                      <button
                        key={t}
                        type="button"
                        aria-pressed={active}
                        onClick={() => setMcpTransport(t)}
                        className="px-3 py-1 rounded-md text-xs font-medium cursor-pointer min-h-[26px]"
                        style={{
                          backgroundColor: active ? 'var(--bg-elevated)' : 'transparent',
                          color: active ? 'var(--text-primary)' : 'var(--text-muted)',
                        }}
                      >
                        {t}
                      </button>
                    );
                  })}
                </div>
              </div>
            </div>

            {mcpTransport === 'stdio' ? (
              <div className="space-y-2.5">
                <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
                  <div>
                    <label htmlFor="mcp-add-cmd" className="text-xs font-medium block mb-1">
                      Command
                    </label>
                    <input
                      id="mcp-add-cmd"
                      type="text"
                      value={mcpCommand}
                      onChange={(e) => setMcpCommand(e.target.value)}
                      placeholder="npx, node, python3, uvx..."
                      className="w-full px-3 py-1.5 rounded-lg border text-xs font-mono"
                      style={{
                        backgroundColor: 'var(--bg-surface)',
                        borderColor: 'var(--border-strong)',
                        color: 'var(--text-primary)',
                      }}
                    />
                  </div>
                  <div>
                    <label htmlFor="mcp-add-args" className="text-xs font-medium block mb-1">
                      Arguments
                    </label>
                    <input
                      id="mcp-add-args"
                      type="text"
                      value={mcpArgs}
                      onChange={(e) => setMcpArgs(e.target.value)}
                      placeholder="-y @modelcontextprotocol/server-filesystem ."
                      className="w-full px-3 py-1.5 rounded-lg border text-xs font-mono"
                      style={{
                        backgroundColor: 'var(--bg-surface)',
                        borderColor: 'var(--border-strong)',
                        color: 'var(--text-primary)',
                      }}
                    />
                  </div>
                </div>
                <div>
                  <label htmlFor="mcp-add-env" className="text-xs font-medium block mb-1">
                    Environment variables (optional KEY=VALUE lines)
                  </label>
                  <textarea
                    id="mcp-add-env"
                    rows={2}
                    value={mcpEnv}
                    onChange={(e) => setMcpEnv(e.target.value)}
                    placeholder="API_TOKEN=..."
                    className="w-full px-3 py-1.5 rounded-lg border text-xs font-mono"
                    style={{
                      backgroundColor: 'var(--bg-surface)',
                      borderColor: 'var(--border-strong)',
                      color: 'var(--text-primary)',
                    }}
                  />
                </div>
              </div>
            ) : (
              <div className="space-y-2.5">
                <div>
                  <label htmlFor="mcp-add-url" className="text-xs font-medium block mb-1">
                    Endpoint URL
                  </label>
                  <input
                    id="mcp-add-url"
                    type="text"
                    value={mcpUrl}
                    onChange={(e) => setMcpUrl(e.target.value)}
                    placeholder="http://127.0.0.1:8000/mcp"
                    className="w-full px-3 py-1.5 rounded-lg border text-xs font-mono"
                    style={{
                      backgroundColor: 'var(--bg-surface)',
                      borderColor: 'var(--border-strong)',
                      color: 'var(--text-primary)',
                    }}
                  />
                </div>
                <div>
                  <label htmlFor="mcp-add-headers" className="text-xs font-medium block mb-1">
                    Headers (optional Name: Value lines)
                  </label>
                  <textarea
                    id="mcp-add-headers"
                    rows={2}
                    value={mcpHeaders}
                    onChange={(e) => setMcpHeaders(e.target.value)}
                    placeholder="Authorization: Bearer ..."
                    className="w-full px-3 py-1.5 rounded-lg border text-xs font-mono"
                    style={{
                      backgroundColor: 'var(--bg-surface)',
                      borderColor: 'var(--border-strong)',
                      color: 'var(--text-primary)',
                    }}
                  />
                </div>
              </div>
            )}
              </>
            )}

            <div className="flex justify-end">
              <button
                type="button"
                disabled={addingServer}
                onClick={() => void handleAddServer()}
                className="px-4 py-1.5 rounded-lg text-xs font-semibold cursor-pointer min-h-[32px] disabled:opacity-50"
                style={{
                  backgroundColor: 'var(--accent)',
                  color: 'var(--accent-contrast)',
                }}
              >
                {addingServer ? 'Connecting…' : 'Add & Connect'}
              </button>
            </div>
          </div>
        )}

        {mcpServers.length === 0 ? (
          <div
            className="p-4 rounded-xl border text-xs"
            style={{
              backgroundColor: 'var(--bg-elevated)',
              borderColor: 'var(--border-subtle)',
              color: 'var(--text-muted)',
            }}
          >
            No MCP servers configured yet. Click &ldquo;Add MCP Server&rdquo; to attach a local stdio or remote HTTP MCP server and toggle its tools individually.
          </div>
        ) : (
          <div className="space-y-3">
            {mcpServers.map((srv) => {
              const serverSwitchId = `mcp-server-${srv.id}`;
              const enabledToolCount = srv.tools.filter((t) => t.enabled).length;
              const isRefreshing = refreshingId === srv.id;

              return (
                <div
                  key={srv.id}
                  className="rounded-xl border overflow-hidden"
                  style={{
                    backgroundColor: 'var(--bg-elevated)',
                    borderColor: 'var(--border-subtle)',
                  }}
                >
                  <div
                    className="flex items-center justify-between gap-3 px-4 py-3 border-b"
                    style={{ borderColor: 'var(--border-subtle)' }}
                  >
                    <div className="min-w-0">
                      <div className="flex items-center gap-2 flex-wrap">
                        <label
                          htmlFor={serverSwitchId}
                          className="text-sm font-medium cursor-pointer"
                        >
                          {srv.name || srv.id}
                        </label>
                        <span
                          className="text-[10px] font-mono px-1.5 py-0.5 rounded border"
                          style={{
                            borderColor: 'var(--border-strong)',
                            color: 'var(--text-muted)',
                          }}
                        >
                          {srv.transport}
                        </span>
                        <span
                          className="text-[11px]"
                          style={{
                            color:
                              srv.status === 'error'
                                ? 'var(--status-error)'
                                : srv.status === 'connected'
                                  ? 'var(--status-success)'
                                  : 'var(--text-muted)',
                          }}
                        >
                          {srv.status === 'connected'
                            ? `${enabledToolCount}/${srv.tools.length} tools`
                            : srv.status}
                        </span>
                      </div>
                      <p
                        className="text-[11px] font-mono m-0 mt-0.5 truncate"
                        style={{ color: 'var(--text-muted)' }}
                      >
                        {srv.transport === 'http'
                          ? srv.url
                          : [srv.command, ...srv.args].join(' ')}
                      </p>
                    </div>

                    <div className="flex items-center gap-1.5 shrink-0">
                      <button
                        type="button"
                        disabled={isRefreshing}
                        onClick={() => void handleRefreshOne(srv)}
                        aria-label={`Refresh tools for ${srv.name || srv.id}`}
                        className="inline-flex items-center gap-1 px-2 py-1 rounded-md border text-[11px] cursor-pointer min-h-[26px] disabled:opacity-50"
                        style={{
                          backgroundColor: 'var(--bg-surface)',
                          borderColor: 'var(--border-strong)',
                          color: 'var(--text-primary)',
                        }}
                      >
                        <RefreshCw
                          className={`w-3 h-3 ${isRefreshing ? 'animate-spin' : ''}`}
                          aria-hidden="true"
                        />
                        <span>Refresh</span>
                      </button>

                      <button
                        type="button"
                        onClick={() => void handleDeleteServer(srv)}
                        aria-label={`Remove ${srv.name || srv.id}`}
                        className="inline-flex items-center justify-center rounded-md border min-w-[28px] min-h-[26px] cursor-pointer"
                        style={{
                          backgroundColor: 'var(--bg-surface)',
                          borderColor: 'var(--border-subtle)',
                          color: 'var(--text-muted)',
                        }}
                      >
                        <Trash2 className="w-3.5 h-3.5" aria-hidden="true" />
                      </button>

                      <SwitchControl
                        id={serverSwitchId}
                        checked={srv.enabled}
                        disabled={saving || !config.enabled}
                        onChange={(checked) => void toggleMcpServer(srv, checked)}
                      />
                    </div>
                  </div>

                  {srv.error && (
                    <div
                      role="alert"
                      className="px-4 py-2 text-xs border-b"
                      style={{
                        borderColor: 'var(--border-subtle)',
                        color: 'var(--status-error)',
                      }}
                    >
                      {srv.error}
                    </div>
                  )}

                  {srv.tools.length > 0 && (
                    <details open className="thought-details">
                      <summary
                        className="flex items-center gap-1.5 px-4 py-2 text-xs font-medium select-none cursor-pointer"
                        style={{ color: 'var(--text-muted)' }}
                      >
                        <ChevronDown
                          className="thought-chevron w-3.5 h-3.5"
                          aria-hidden="true"
                        />
                        <span>Discovered tools ({srv.tools.length})</span>
                      </summary>
                      <div
                        className="divide-y border-t"
                        style={{ borderColor: 'var(--border-subtle)' }}
                      >
                        {srv.tools.map((tool) => {
                          const toolSwitchId = `mcp-tool-${srv.id}-${tool.name}`;
                          return (
                            <div
                              key={tool.name}
                              className="flex items-center justify-between gap-4 px-4 py-2.5"
                              style={{ borderColor: 'var(--border-subtle)' }}
                            >
                              <div className="min-w-0">
                                <label
                                  htmlFor={toolSwitchId}
                                  className="text-xs font-mono font-medium cursor-pointer"
                                  style={{ color: 'var(--text-primary)' }}
                                >
                                  {tool.name}
                                </label>
                                {tool.description && (
                                  <p
                                    className="text-xs m-0 mt-0.5"
                                    style={{ color: 'var(--text-muted)' }}
                                  >
                                    {tool.description}
                                  </p>
                                )}
                              </div>
                              <SwitchControl
                                id={toolSwitchId}
                                checked={tool.enabled}
                                disabled={saving || !config.enabled || !srv.enabled}
                                onChange={(checked) =>
                                  void toggleMcpTool(srv, tool.name, checked)
                                }
                              />
                            </div>
                          );
                        })}
                      </div>
                    </details>
                  )}
                </div>
              );
            })}
          </div>
        )}
      </section>
    </div>
  );
}
