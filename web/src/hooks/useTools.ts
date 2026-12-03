import { useCallback, useEffect, useState } from 'react';
import type {
  McpRefreshResult,
  McpServerConfigPayload,
  ToolsPatch,
  ToolsStateResponse,
} from '../types/config';

async function readJson(res: Response): Promise<Record<string, unknown> | null> {
  const text = await res.text();
  if (!text.trim()) return null;
  try {
    return JSON.parse(text) as Record<string, unknown>;
  } catch {
    return null;
  }
}

export function useTools() {
  const [toolsState, setToolsState] = useState<ToolsStateResponse | null>(null);
  const [loading, setLoading] = useState(true);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const refreshTools = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const res = await fetch('/api/tools');
      const data = await readJson(res);
      if (!res.ok || !data) {
        throw new Error(
          (data?.error as string) || `HTTP ${res.status} ${res.statusText}`.trim(),
        );
      }
      setToolsState(data as unknown as ToolsStateResponse);
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Failed loading tools config');
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void refreshTools();
  }, [refreshTools]);

  const updateTools = useCallback(
    async (patch: ToolsPatch): Promise<ToolsStateResponse> => {
      setSaving(true);
      setError(null);
      try {
        const res = await fetch('/api/tools', {
          method: 'PUT',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify(patch),
        });
        const data = await readJson(res);
        if (!res.ok || !data) {
          throw new Error(
            (data?.error as string) ||
              `HTTP ${res.status} ${res.statusText}`.trim(),
          );
        }
        const next = data as unknown as ToolsStateResponse;
        setToolsState(next);
        return next;
      } catch (err) {
        const msg = err instanceof Error ? err.message : 'Failed saving tools config';
        setError(msg);
        throw err;
      } finally {
        setSaving(false);
      }
    },
    [],
  );

  const refreshMcpServer = useCallback(
    async (
      target: { id?: string; server?: McpServerConfigPayload },
    ): Promise<McpRefreshResult> => {
      setError(null);
      const res = await fetch('/api/tools/mcp/refresh', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(target),
      });
      const data = await readJson(res);
      if (!res.ok || !data) {
        throw new Error(
          (data?.error as string) || `HTTP ${res.status} ${res.statusText}`.trim(),
        );
      }
      const result = data as unknown as McpRefreshResult;
      await refreshTools();
      return result;
    },
    [refreshTools],
  );

  return {
    toolsState,
    loading,
    saving,
    error,
    refreshTools,
    updateTools,
    refreshMcpServer,
  };
}
