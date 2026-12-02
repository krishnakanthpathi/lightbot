import { isValidElement, type ReactNode } from 'react';
import Markdown from 'react-markdown';
import remarkGfm from 'remark-gfm';
import { CodeViewer } from './CodeViewer';
import { MermaidViewer } from './MermaidViewer';

interface MarkdownTextProps {
  text: string;
  isStreaming?: boolean;
}

function extractRawText(node: ReactNode): string {
  if (typeof node === 'string' || typeof node === 'number') {
    return String(node);
  }
  if (Array.isArray(node)) {
    return node.map(extractRawText).join('');
  }
  if (isValidElement<{ children?: ReactNode }>(node)) {
    return extractRawText(node.props.children);
  }
  return '';
}

function extractLanguage(node: ReactNode): string | undefined {
  if (isValidElement<{ className?: string }>(node)) {
    const cls = node.props.className || '';
    const match = /language-([^\s]+)/.exec(cls);
    return match?.[1];
  }
  return undefined;
}

export function MarkdownText({ text, isStreaming = false }: MarkdownTextProps) {
  if (!text) {
    return null;
  }

  return (
    <div className="prose-chat">
      <Markdown
        remarkPlugins={[remarkGfm]}
        components={{
          pre: ({ children }) => {
            const codeChild = Array.isArray(children) ? children[0] : children;
            const rawCode = extractRawText(codeChild);
            const lang = extractLanguage(codeChild);

            if (lang?.toLowerCase() === 'mermaid') {
              return <MermaidViewer code={rawCode} isStreaming={isStreaming} />;
            }
            return <CodeViewer code={rawCode} language={lang} />;
          },
        }}
      >
        {text}
      </Markdown>
    </div>
  );
}
