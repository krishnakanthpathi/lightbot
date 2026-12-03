import DOMPurify from 'dompurify';
import { Check, Code2, Copy, GitBranch } from 'lucide-react';
import mermaid from 'mermaid';
import { memo, useEffect, useId, useLayoutEffect, useRef, useState } from 'react';
import { CodeViewer } from './CodeViewer';

let renderQueue: Promise<void> = Promise.resolve();
let renderSeq = 0;

const MAX_SVG_CACHE = 80;
const svgRenderCache = new Map<string, string>();

function setCachedSvg(key: string, svg: string) {
  if (svgRenderCache.size >= MAX_SVG_CACHE && !svgRenderCache.has(key)) {
    const oldestKey = svgRenderCache.keys().next().value;
    if (oldestKey !== undefined) {
      svgRenderCache.delete(oldestKey);
    }
  }
  svgRenderCache.set(key, svg);
}

function readIsDarkMode(): boolean {
  const explicit = document.documentElement.getAttribute('data-theme');
  if (explicit === 'dark') return true;
  if (explicit === 'light') return false;
  return window.matchMedia('(prefers-color-scheme: dark)').matches;
}

function useEffectiveDarkMode(): boolean {
  const [isDark, setIsDark] = useState(readIsDarkMode);

  useEffect(() => {
    const sync = () => setIsDark(readIsDarkMode());
    const mq = window.matchMedia('(prefers-color-scheme: dark)');
    mq.addEventListener('change', sync);

    const observer = new MutationObserver(sync);
    observer.observe(document.documentElement, {
      attributes: true,
      attributeFilter: ['data-theme'],
    });

    return () => {
      mq.removeEventListener('change', sync);
      observer.disconnect();
    };
  }, []);

  return isDark;
}

function getMonochromeThemeVariables(isDark: boolean) {
  if (isDark) {
    return {
      darkMode: true,
      background: 'transparent',
      primaryColor: '#1e1e23',
      primaryTextColor: '#f4f4f6',
      primaryBorderColor: '#52525e',
      lineColor: '#9494a0',
      secondaryColor: '#161619',
      tertiaryColor: '#25252b',
      textColor: '#f4f4f6',
      mainBkg: '#1e1e23',
      nodeBorder: '#52525e',
      clusterBkg: '#121215',
      clusterBorder: '#34343d',
      edgeLabelBackground: '#161619',
      actorBkg: '#1e1e23',
      actorBorder: '#52525e',
      actorTextColor: '#f4f4f6',
      signalColor: '#d4d4dc',
      signalTextColor: '#f4f4f6',
      labelBoxBkgColor: '#161619',
      labelBoxBorderColor: '#383842',
      labelTextColor: '#f4f4f6',
      noteBkgColor: '#18181c',
      noteBorderColor: '#383842',
      noteTextColor: '#d4d4dc',
      fontFamily: 'Inter, -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif',
    };
  }
  return {
    darkMode: false,
    background: 'transparent',
    primaryColor: '#f2f2f5',
    primaryTextColor: '#0f0f12',
    primaryBorderColor: '#8e8e9c',
    lineColor: '#52525b',
    secondaryColor: '#e7e7ec',
    tertiaryColor: '#ffffff',
    textColor: '#0f0f12',
    mainBkg: '#f2f2f5',
    nodeBorder: '#8e8e9c',
    clusterBkg: '#fafafa',
    clusterBorder: '#d4d4dc',
    edgeLabelBackground: '#ffffff',
    actorBkg: '#f2f2f5',
    actorBorder: '#8e8e9c',
    actorTextColor: '#0f0f12',
    signalColor: '#27272a',
    signalTextColor: '#0f0f12',
    labelBoxBkgColor: '#ffffff',
    labelBoxBorderColor: '#c8c8d2',
    labelTextColor: '#0f0f12',
    noteBkgColor: '#f5f5f7',
    noteBorderColor: '#d4d4dc',
    noteTextColor: '#27272a',
    fontFamily: 'Inter, -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif',
  };
}

interface MermaidViewerProps {
  code: string;
  isStreaming?: boolean;
}

export const MermaidViewer = memo(function MermaidViewer({
  code,
  isStreaming = false,
}: MermaidViewerProps) {
  const reactId = useId().replace(/[^a-zA-Z0-9_-]/g, '_');
  const isDark = useEffectiveDarkMode();

  const canvasRef = useRef<HTMLDivElement>(null);
  const cleanCode = code.replace(/\n$/, '').trim();
  const cacheKey = `${isDark ? 'd' : 'l'}:${cleanCode}`;

  const [view, setView] = useState<'diagram' | 'code'>('diagram');
  const [svgMarkup, setSvgMarkup] = useState<string>(() =>
    cleanCode ? svgRenderCache.get(cacheKey) ?? '' : '',
  );
  const [renderError, setRenderError] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);

  useEffect(() => {
    let cancelled = false;
    if (!cleanCode) {
      setSvgMarkup('');
      setRenderError(null);
      return;
    }

    if (!isStreaming) {
      const cached = svgRenderCache.get(cacheKey);
      if (cached) {
        setSvgMarkup(cached);
        setRenderError(null);
        return;
      }
    }

    const timer = window.setTimeout(() => {
      renderQueue = renderQueue
        .then(async () => {
          if (cancelled) return;
          mermaid.initialize({
            startOnLoad: false,
            securityLevel: 'strict',
            suppressErrorRendering: true,
            htmlLabels: false,
            flowchart: { htmlLabels: false, useMaxWidth: false },
            sequence: { useMaxWidth: false },
            class: { htmlLabels: false, useMaxWidth: false },
            state: { useMaxWidth: false },
            er: { useMaxWidth: false },
            gantt: { useMaxWidth: false },
            journey: { useMaxWidth: false },
            pie: { useMaxWidth: false },
            gitGraph: { useMaxWidth: false },
            c4: { useMaxWidth: false },
            architecture: { useMaxWidth: false },
            theme: 'base',
            themeVariables: getMonochromeThemeVariables(isDark),
          });

          const parsed = await mermaid.parse(cleanCode, { suppressErrors: true });
          if (!parsed) {
            if (!cancelled && !isStreaming) {
              setSvgMarkup('');
              setRenderError('Invalid Mermaid diagram syntax.');
            }
            return;
          }

          renderSeq += 1;
          const uniqueId = `lightbot_mmd_${reactId}_${renderSeq}`;
          const { svg } = await mermaid.render(uniqueId, cleanCode);
          const sanitized = DOMPurify.sanitize(svg, {
            USE_PROFILES: { svg: true, svgFilters: true },
          });
          if (!isStreaming) {
            setCachedSvg(cacheKey, sanitized);
          }
          if (!cancelled) {
            setSvgMarkup(sanitized);
            setRenderError(null);
          }
        })
        .catch((err) => {
          if (!cancelled && !isStreaming) {
            setSvgMarkup('');
            setRenderError(
              err instanceof Error ? err.message : 'Failed to render Mermaid diagram',
            );
          }
        });
    }, isStreaming ? 160 : 0);

    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [cacheKey, cleanCode, isDark, isStreaming, reactId]);

  useLayoutEffect(() => {
    const svgEl = canvasRef.current?.querySelector('svg');
    if (!svgEl) return;

    // Ensure wide diagrams keep their natural viewBox width so .mermaid-canvas can scroll horizontally.
    svgEl.style.maxWidth = 'none';
    const vb = svgEl.getAttribute('viewBox');
    if (vb) {
      const parts = vb.trim().split(/[\s,]+/).map(Number);
      if (parts.length === 4 && parts[2] > 0 && parts[3] > 0) {
        const wAttr = svgEl.getAttribute('width');
        if (!wAttr || wAttr.includes('%')) {
          svgEl.setAttribute('width', String(Math.ceil(parts[2])));
          svgEl.setAttribute('height', String(Math.ceil(parts[3])));
        }
      }
    }
  }, [svgMarkup, view]);

  const handleCopy = async () => {
    try {
      await navigator.clipboard.writeText(cleanCode);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1500);
    } catch {
      // Clipboard unavailable in restricted contexts
    }
  };

  return (
    <div
      className="my-3 rounded-xl border overflow-hidden"
      style={{
        backgroundColor: 'var(--bg-surface)',
        borderColor: 'var(--border-subtle)',
      }}
    >
      <div
        className="flex items-center justify-between gap-2 px-3 py-1.5 border-b text-xs"
        style={{
          backgroundColor: 'var(--bg-elevated)',
          borderColor: 'var(--border-subtle)',
          color: 'var(--text-muted)',
        }}
      >
        <div className="flex items-center gap-1.5 min-w-0">
          <GitBranch className="w-3.5 h-3.5 shrink-0" aria-hidden="true" />
          <span
            className="font-mono text-[11px] font-medium"
            style={{ color: 'var(--text-primary)' }}
          >
            mermaid
          </span>
          {isStreaming && !svgMarkup && (
            <span className="text-[11px] opacity-75">· streaming…</span>
          )}
        </div>

        <div className="flex items-center gap-1.5 shrink-0">
          <div
            className="inline-flex rounded-md p-0.5 border"
            style={{
              backgroundColor: 'var(--bg-surface)',
              borderColor: 'var(--border-subtle)',
            }}
          >
            <button
              type="button"
              aria-pressed={view === 'diagram'}
              onClick={() => setView('diagram')}
              className="px-2 py-0.5 rounded text-[11px] font-medium cursor-pointer min-h-[24px]"
              style={{
                backgroundColor:
                  view === 'diagram' ? 'var(--bg-elevated)' : 'transparent',
                color:
                  view === 'diagram' ? 'var(--text-primary)' : 'var(--text-muted)',
              }}
            >
              Diagram
            </button>
            <button
              type="button"
              aria-pressed={view === 'code'}
              onClick={() => setView('code')}
              className="inline-flex items-center gap-1 px-2 py-0.5 rounded text-[11px] font-medium cursor-pointer min-h-[24px]"
              style={{
                backgroundColor:
                  view === 'code' ? 'var(--bg-elevated)' : 'transparent',
                color:
                  view === 'code' ? 'var(--text-primary)' : 'var(--text-muted)',
              }}
            >
              <Code2 className="w-3 h-3" aria-hidden="true" />
              <span>Code</span>
            </button>
          </div>

          <button
            type="button"
            onClick={handleCopy}
            aria-label={copied ? 'Copied Mermaid code' : 'Copy Mermaid code'}
            className="inline-flex items-center gap-1 px-2 py-0.5 rounded-md text-[11px] font-medium border cursor-pointer min-h-[26px]"
            style={{
              backgroundColor: 'var(--bg-surface)',
              borderColor: 'var(--border-subtle)',
              color: copied ? 'var(--status-success)' : 'var(--text-primary)',
            }}
          >
            {copied ? (
              <>
                <Check className="w-3 h-3" aria-hidden="true" />
                <span>Copied</span>
              </>
            ) : (
              <>
                <Copy className="w-3 h-3" aria-hidden="true" />
                <span>Copy</span>
              </>
            )}
          </button>
        </div>
      </div>

      {view === 'code' ? (
        <pre
          className="m-0 p-3 overflow-auto max-h-[70vh] text-[13px] leading-[1.55] font-mono whitespace-pre"
          style={{
            backgroundColor: 'var(--code-bg)',
            color: 'var(--code-fg)',
          }}
        >
          <code>{cleanCode}</code>
        </pre>
      ) : svgMarkup ? (
        <div
          ref={canvasRef}
          className="mermaid-canvas p-4 overflow-auto max-h-[70vh]"
          dangerouslySetInnerHTML={{ __html: svgMarkup }}
        />
      ) : renderError ? (
        <div className="p-3 space-y-2">
          <p
            role="alert"
            className="text-xs m-0"
            style={{ color: 'var(--status-error)' }}
          >
            {renderError}
          </p>
          <CodeViewer code={cleanCode} language="mermaid" />
        </div>
      ) : (
        <div
          className="p-4 text-xs font-mono whitespace-pre-wrap"
          style={{ color: 'var(--text-muted)' }}
        >
          {cleanCode}
        </div>
      )}
    </div>
  );
});
