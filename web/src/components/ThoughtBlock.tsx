import { ChevronDown, Sparkles } from 'lucide-react';
import { useState } from 'react';

interface ThoughtBlockProps {
  text: string;
  isStreaming: boolean;
  defaultOpen?: boolean;
}

export function ThoughtBlock({
  text,
  isStreaming,
  defaultOpen = true,
}: ThoughtBlockProps) {
  const [isOpen, setIsOpen] = useState(defaultOpen);
  const trimmed = text.trim();
  if (!trimmed && !isStreaming) {
    return null;
  }

  const wordCount = trimmed ? trimmed.split(/\s+/).length : 0;

  return (
    <details
      className="thought-details bg-transparent border-0 mb-3"
      open={isOpen}
      onToggle={(e) => {
        const nextOpen = e.currentTarget.open;
        if (nextOpen !== isOpen) {
          setIsOpen(nextOpen);
        }
      }}
    >
      <summary
        className="inline-flex items-center gap-1.5 py-1 text-xs font-medium select-none min-h-[30px]"
        style={{ color: 'var(--text-muted)' }}
      >
        <ChevronDown
          className="thought-chevron w-3.5 h-3.5 shrink-0 opacity-75"
          aria-hidden="true"
        />
        <Sparkles
          className={`w-3.5 h-3.5 shrink-0 ${isStreaming ? 'animate-pulse opacity-100' : 'opacity-70'}`}
          style={{ color: isStreaming ? 'var(--text-primary)' : 'var(--text-muted)' }}
          aria-hidden="true"
        />
        <span>{isStreaming ? 'Thinking…' : 'Thought'}</span>
        {!isStreaming && wordCount > 0 && (
          <span className="opacity-65">· {wordCount} words</span>
        )}
      </summary>

      <div
        className="pl-5 pt-1 pb-1.5 text-xs leading-relaxed whitespace-pre-wrap opacity-80"
        style={{ color: 'var(--text-muted)' }}
      >
        {text || (isStreaming ? '…' : '')}
      </div>
    </details>
  );
}
