import { Check, Copy } from 'lucide-react';
import { type ReactNode, useState } from 'react';
import Markdown from 'react-markdown';
import remarkGfm from 'remark-gfm';

interface MarkdownTextProps {
  text: string;
}

function PreBlock({ children }: { children?: ReactNode }) {
  const [copied, setCopied] = useState(false);

  const extractText = (node: ReactNode): string => {
    if (typeof node === 'string' || typeof node === 'number') {
      return String(node);
    }
    if (Array.isArray(node)) {
      return node.map(extractText).join('');
    }
    if (node && typeof node === 'object' && 'props' in node) {
      const props = (node as { props?: { children?: ReactNode } }).props;
      return extractText(props?.children);
    }
    return '';
  };

  const handleCopy = async () => {
    const raw = extractText(children).replace(/\n$/, '');
    try {
      await navigator.clipboard.writeText(raw);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1500);
    } catch {
      // Clipboard may be unavailable in restricted contexts
    }
  };

  return (
    <div className="relative group my-2">
      <button
        type="button"
        onClick={handleCopy}
        aria-label={copied ? 'Copied code' : 'Copy code'}
        className="absolute right-2 top-2 inline-flex items-center gap-1 px-2 py-1 rounded text-[11px] font-medium bg-zinc-800 text-zinc-200 border border-zinc-700 opacity-85 hover:opacity-100 cursor-pointer min-h-[26px]"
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
      <pre>{children}</pre>
    </div>
  );
}

export function MarkdownText({ text }: MarkdownTextProps) {
  if (!text) {
    return null;
  }

  return (
    <div className="prose-chat">
      <Markdown
        remarkPlugins={[remarkGfm]}
        components={{
          pre: ({ children }) => <PreBlock>{children}</PreBlock>,
        }}
      >
        {text}
      </Markdown>
    </div>
  );
}
