import { Check, Copy } from 'lucide-react';
import { common, createLowlight } from 'lowlight';
import { type ReactNode, useMemo, useState } from 'react';

const lowlight = createLowlight(common);

type HastRoot = ReturnType<typeof lowlight.highlight>;
type HastNode = HastRoot['children'][number];

const LANGUAGE_ALIASES: Record<string, string> = {
  py: 'python',
  js: 'javascript',
  ts: 'typescript',
  tsx: 'typescript',
  jsx: 'javascript',
  sh: 'bash',
  zsh: 'bash',
  shell: 'bash',
  yml: 'yaml',
  rs: 'rust',
  md: 'markdown',
};

function renderHastNodes(nodes: HastNode[], prefix: string): ReactNode[] {
  return nodes.map((node, idx) => {
    const key = `${prefix}-${idx}`;
    if (node.type === 'text') {
      return node.value;
    }
    if (node.type === 'element') {
      const classes = Array.isArray(node.properties?.className)
        ? node.properties.className.join(' ')
        : undefined;
      return (
        <span key={key} className={classes}>
          {renderHastNodes(node.children as HastNode[], key)}
        </span>
      );
    }
    return null;
  });
}

function highlightCode(code: string, language?: string): { tree: HastRoot | null; detectedLang: string } {
  const rawLang = (language || '').trim().toLowerCase();
  const normalized = LANGUAGE_ALIASES[rawLang] || rawLang;

  if (!code) {
    return { tree: null, detectedLang: rawLang || 'text' };
  }

  try {
    if (normalized && lowlight.registered(normalized)) {
      return {
        tree: lowlight.highlight(normalized, code),
        detectedLang: rawLang || normalized,
      };
    }
    if (normalized === 'text' || normalized === 'plaintext' || normalized === 'txt') {
      return { tree: null, detectedLang: 'text' };
    }
    const auto = lowlight.highlightAuto(code);
    return {
      tree: auto,
      detectedLang: rawLang || (auto.data?.language ?? 'text'),
    };
  } catch {
    return { tree: null, detectedLang: rawLang || 'text' };
  }
}

interface CodeViewerProps {
  code: string;
  language?: string;
}

export function CodeViewer({ code, language }: CodeViewerProps) {
  const [copied, setCopied] = useState(false);

  const cleanCode = code.replace(/\n$/, '');
  const lines = useMemo(() => cleanCode.split('\n'), [cleanCode]);

  const { tree, detectedLang } = useMemo(
    () => highlightCode(cleanCode, language),
    [cleanCode, language],
  );

  const highlighted = useMemo(
    () => (tree ? renderHastNodes(tree.children, 'hl') : cleanCode),
    [tree, cleanCode],
  );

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
      className="code-viewer my-3 rounded-xl border overflow-hidden"
      style={{
        backgroundColor: 'var(--code-bg)',
        borderColor: 'var(--code-border)',
        color: 'var(--code-fg)',
      }}
    >
      <div
        className="flex items-center justify-between gap-2 px-3 py-1.5 border-b text-xs"
        style={{
          backgroundColor: 'var(--code-header-bg)',
          borderColor: 'var(--code-border)',
          color: 'var(--hl-comment)',
        }}
      >
        <div className="flex items-center gap-2 min-w-0">
          <span
            className="font-mono text-[11px] font-medium lowercase truncate"
            style={{ color: 'var(--code-fg)' }}
          >
            {detectedLang}
          </span>
          <span className="text-[11px]" style={{ color: 'var(--hl-comment)' }}>
            · {lines.length} {lines.length === 1 ? 'line' : 'lines'}
          </span>
        </div>

        <button
          type="button"
          onClick={handleCopy}
          aria-label={copied ? 'Copied code' : `Copy ${detectedLang} code`}
          className="inline-flex items-center gap-1 px-2 py-0.5 rounded-md text-[11px] font-medium border cursor-pointer min-h-[26px] shrink-0"
          style={{
            backgroundColor: 'var(--code-bg)',
            borderColor: 'var(--code-border)',
            color: copied ? '#50fa7b' : 'var(--code-fg)',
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

      <div className="overflow-x-auto flex text-[13px] leading-[1.55] font-mono">
        {lines.length > 1 && (
          <div
            aria-hidden="true"
            className="select-none py-3 pl-3 pr-2.5 text-right border-r shrink-0 tabular-nums"
            style={{
              borderColor: 'var(--code-border)',
              color: 'var(--hl-comment)',
            }}
          >
            {lines.map((_, idx) => (
              <div key={idx}>{idx + 1}</div>
            ))}
          </div>
        )}

        <pre className="m-0 p-3 flex-1 min-w-max bg-transparent border-0 overflow-visible">
          <code className="hljs block bg-transparent p-0 border-0 font-mono whitespace-pre">
            {highlighted}
          </code>
        </pre>
      </div>
    </div>
  );
}
