import { useCallback, useEffect, useState } from 'react';
import type { BotConfig, ConfigPatch } from '../types/config';

export interface ModelsLookupOptions {
  baseUrl?: string;
  apiKey?: string;
}

export function useConfig() {
  const [config, setConfig] = useState<BotConfig | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [availableModels, setAvailableModels] = useState<string[]>([]);
  const [modelsError, setModelsError] = useState<string | null>(null);
  const [fetchingModels, setFetchingModels] = useState(false);

  const refreshConfig = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const res = await fetch('/api/config');
      const data = await res.json();
      if (!res.ok) {
        throw new Error(data.error || `HTTP ${res.status}`);
      }
      setConfig(data as BotConfig);
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Failed loading config');
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void refreshConfig();
  }, [refreshConfig]);

  const saveConfig = useCallback(async (patch: ConfigPatch): Promise<BotConfig> => {
    const res = await fetch('/api/config', {
      method: 'PUT',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(patch),
    });
    const data = await res.json();
    if (!res.ok) {
      throw new Error(data.error || `HTTP ${res.status}`);
    }
    const updated = data as BotConfig;
    setConfig(updated);
    return updated;
  }, []);

  const clearModels = useCallback(() => {
    setAvailableModels([]);
    setModelsError(null);
  }, []);

  const fetchModels = useCallback(async (opts?: ModelsLookupOptions) => {
    setFetchingModels(true);
    setModelsError(null);
    try {
      const hasOverride =
        Boolean(opts?.baseUrl?.trim()) || Boolean(opts?.apiKey?.trim());
      const res = await fetch(
        '/api/models',
        hasOverride
          ? {
              method: 'POST',
              headers: { 'Content-Type': 'application/json' },
              body: JSON.stringify({
                openai_base_url: opts?.baseUrl?.trim() || undefined,
                openai_api_key: opts?.apiKey?.trim() || undefined,
              }),
            }
          : { method: 'GET' },
      );
      const data = await res.json();
      if (data.error) {
        setModelsError(String(data.error));
      }
      setAvailableModels(Array.isArray(data.models) ? data.models : []);
    } catch (err) {
      setAvailableModels([]);
      setModelsError(err instanceof Error ? err.message : 'Failed listing models');
    } finally {
      setFetchingModels(false);
    }
  }, []);

  return {
    config,
    loading,
    error,
    availableModels,
    modelsError,
    fetchingModels,
    refreshConfig,
    saveConfig,
    fetchModels,
    clearModels,
  };
}
