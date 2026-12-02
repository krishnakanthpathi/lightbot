import { ChevronDown, Sparkles } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';

interface ThoughtBlockProps {
  text: string;
  isStreaming: boolean;
  defaultOpen?: boolean;
  forceOpen?: boolean;
}

export function ThoughtBlock({
  text,
  isStreaming,
  defaultOpen = true,
  forceOpen = false,
}: ThoughtBlockProps) {
  const [isOpen, setIsOpen] = useState(() =>
    forceOpen ? true : isStreaming ? defaultOpen : false,
  );
  const prevStreamingRef = useRef(isStreaming);
  const prevForceOpenRef = useRef(forceOpen);

  useEffect(() => {
    if (forceOpen && !prevForceOpenRef.current) {
      setIsOpen(true);
    } else if (!forceOpen && prevForceOpenRef.current && !isStreaming) {
      setIsOpen(false);
    }
    prevForceOpenRef.current = forceOpen;
  }, [forceOpen, isStreaming]);

  useEffect(() => {
    // Auto-collapse once thinking finishes unless Verbose mode keeps steps open.
    if (prevStreamingRef.current && !isStreaming && !forceOpen) {
      setIsOpen(false);
    }
    prevStreamingRef.current = isStreaming;
  }, [isStreaming, forceOpen]);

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
