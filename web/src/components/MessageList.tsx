import type { FileUIPart } from 'ai';
import { ArrowDown, RotateCcw } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { CONVERSATION_WIDTH_CLASS } from '../hooks/usePreferences';
import type { ReviewTarget, TurnFileChanges } from '../types/changes';
import type {
  ConversationStepsPreference,
  ConversationWidthPreference,
  MessageDensity,
} from '../types/config';
import { FileChangesCard } from './FileChangesCard';
import { type LightBotMessage, MessagePart } from './MessagePart';

interface MessageListProps {
  messages: LightBotMessage[];
  status: 'submitted' | 'streaming' | 'ready' | 'error';
  error: Error | undefined;
  defaultThoughtsOpen: boolean;
  conversationSteps: ConversationStepsPreference;
  conversationWidth: ConversationWidthPreference;
  autoScroll: boolean;
  density: MessageDensity;
  activeReview?: ReviewTarget | null;
  onRetry: () => void;
  onSelectStarter: (prompt: string) => void;
  onApproveTool?: (approvalId: string, approved: boolean) => void;
  onAnswerQuestion?: (toolCallId: string, output: unknown) => void;
  onOpenReview?: (target: ReviewTarget) => void;
}

const STARTER_PROMPTS = [
  'Think step by step: why is the sky blue?',
  'Compare Rust and TypeScript in 4 concise points.',
  'Solve 37 × 48 and show your reasoning.',
];

function extractMessageFileChanges(message: LightBotMessage): TurnFileChanges | null {
  for (let i = message.parts.length - 1; i >= 0; i -= 1) {
    const part = message.parts[i];
    if (part.type === 'data-file-changes' && part.data?.files?.length > 0) {
      return part.data;
    }
  }
  return null;
}

function findTurnPrompt(messages: LightBotMessage[], assistantIdx: number): string {
  for (let i = assistantIdx - 1; i >= 0; i -= 1) {
    const m = messages[i];
    if (m.role !== 'user') continue;
    const text = m.parts
      .filter((p) => p.type === 'text')
      .map((p) => p.text)
      .join(' ')
      .replace(/\s+/g, ' ')
      .trim();
    if (text) return text;
  }
  return '';
}

export function MessageList({
  messages,
  status,
  error,
  defaultThoughtsOpen,
  conversationSteps,
  conversationWidth,
  autoScroll,
  density,
  activeReview,
  onRetry,
  onSelectStarter,
  onApproveTool,
  onAnswerQuestion,
  onOpenReview,
}: MessageListProps) {
  const scrollRef = useRef<HTMLDivElement>(null);
  const stickToBottomRef = useRef(true);
  const [showJumpButton, setShowJumpButton] = useState(false);

  const handleScroll = () => {
    const el = scrollRef.current;
    if (!el) return;
    const distance = el.scrollHeight - el.scrollTop - el.clientHeight;
    const nearBottom = distance < 96;
    stickToBottomRef.current = nearBottom;
    const shouldShow = !nearBottom;
    setShowJumpButton((prev) => (prev === shouldShow ? prev : shouldShow));
  };

  const scrollToBottom = (behavior: ScrollBehavior = 'smooth') => {
    const el = scrollRef.current;
    if (!el) return;
    stickToBottomRef.current = true;
    setShowJumpButton(false);
    el.scrollTo({ top: el.scrollHeight, behavior });
  };

  useEffect(() => {
    if (autoScroll && stickToBottomRef.current && scrollRef.current) {
      scrollRef.current.scrollTop = scrollRef.current.scrollHeight;
    }
  }, [messages, status, error, autoScroll]);

  const isGenerating = status === 'submitted' || status === 'streaming';
  const spacingClass = density === 'compact' ? 'space-y-4' : 'space-y-6';

  return (
    <main className="relative flex-1 min-h-0 flex flex-col">
      <div
        ref={scrollRef}
        onScroll={handleScroll}
        className="flex-1 overflow-y-auto px-4 py-6"
      >
        <div className={`${CONVERSATION_WIDTH_CLASS[conversationWidth]} mx-auto`}>
          {messages.length === 0 ? (
            <div className="flex flex-col items-center text-center py-20 px-4">
              <h2 className="text-xl font-semibold tracking-tight mb-2">
                LightBot
              </h2>
              <p
                className="text-sm max-w-md mb-6"
                style={{ color: 'var(--text-muted)' }}
              >
                Streaming chat with live thinking steps.
              </p>

              <div className="flex flex-wrap justify-center gap-2 max-w-xl">
                {STARTER_PROMPTS.map((prompt) => (
                  <button
                    key={prompt}
                    type="button"
                    onClick={() => onSelectStarter(prompt)}
                    className="px-3.5 py-2 rounded-xl text-xs sm:text-sm border text-left transition-colors cursor-pointer min-h-[36px]"
                    style={{
                      backgroundColor: 'var(--bg-surface)',
                      borderColor: 'var(--border-subtle)',
                      color: 'var(--text-primary)',
                    }}
                  >
                    {prompt}
                  </button>
                ))}
              </div>
            </div>
          ) : (
            <div className={spacingClass}>
              {messages.map((message, idx) => {
                const isUser = message.role === 'user';
                const isLast = idx === messages.length - 1;
                const hasVisibleContent = message.parts.some(
                  (p) =>
                    ((p.type === 'text' || p.type === 'reasoning') &&
                      p.text.trim().length > 0) ||
                    p.type === 'dynamic-tool' ||
                    p.type === 'data-file-changes' ||
                    p.type.startsWith('tool-'),
                );

                if (isUser) {
                  const userText = message.parts
                    .filter((p) => p.type === 'text')
                    .map((p) => p.text)
                    .join('\n');
                  const userImages = message.parts.filter(
                    (p): p is FileUIPart =>
                      p.type === 'file' &&
                      (p.mediaType.startsWith('image') || p.url.startsWith('data:image/')),
                  );
                  return (
                    <div key={message.id} className="flex justify-end">
                      <div
                        className="max-w-[82%] px-4 py-2.5 rounded-2xl leading-relaxed whitespace-pre-wrap border space-y-2"
                        style={{
                          backgroundColor: 'var(--bg-user)',
                          borderColor: 'var(--border-subtle)',
                          color: 'var(--text-primary)',
                          fontSize: 'var(--font-size-base)',
                        }}
                      >
                        {userImages.length > 0 && (
                          <div className="flex flex-wrap gap-2">
                            {userImages.map((img, i) => (
                              <img
                                key={`${message.id}-img-${i}`}
                                src={img.url}
                                alt={img.filename || 'Attached image'}
                                className="max-h-56 max-w-[260px] rounded-xl object-contain border"
                                style={{ borderColor: 'var(--border-subtle)' }}
                              />
                            ))}
                          </div>
                        )}
                        {userText && <div>{userText}</div>}
                      </div>
                    </div>
                  );
                }

                const stepCount = message.parts.filter(
                  (p) =>
                    p.type === 'reasoning' ||
                    p.type === 'text' ||
                    p.type === 'dynamic-tool' ||
                    p.type.startsWith('tool-'),
                ).length;

                const fileChanges = extractMessageFileChanges(message);
                const turnPrompt = fileChanges ? findTurnPrompt(messages, idx) : '';

                return (
                  <article key={message.id} className="min-w-0">
                    <div
                      className="text-xs font-medium mb-1.5 flex items-center gap-2"
                      style={{ color: 'var(--text-muted)' }}
                    >
                      <span>LightBot</span>
                      {conversationSteps === 'verbose' && stepCount > 0 && (
                        <span className="opacity-65 font-normal">
                          · {stepCount} {stepCount === 1 ? 'part' : 'parts'}
                        </span>
                      )}
                    </div>

                    {message.parts.map((part, pIdx) => (
                      <MessagePart
                        key={`${message.id}-${pIdx}`}
                        part={part}
                        defaultThoughtsOpen={defaultThoughtsOpen}
                        forceThoughtsOpen={conversationSteps === 'verbose'}
                        isMessageStreaming={isLast && isGenerating}
                        onApproveTool={onApproveTool}
                        onAnswerQuestion={onAnswerQuestion}
                      />
                    ))}

                    {fileChanges && onOpenReview && (
                      <FileChangesCard
                        changes={fileChanges}
                        activeReviewOpen={activeReview?.messageId === message.id}
                        onOpenReview={(selectedPath) =>
                          onOpenReview({
                            messageId: message.id,
                            turnPrompt,
                            changes: fileChanges,
                            selectedPath,
                          })
                        }
                      />
                    )}

                    {isLast && isGenerating && !hasVisibleContent && (
                      <div
                        className="text-xs py-1.5 animate-pulse"
                        style={{ color: 'var(--text-muted)' }}
                      >
                        Thinking…
                      </div>
                    )}
                  </article>
                );
              })}

              {status === 'submitted' &&
                messages[messages.length - 1]?.role === 'user' && (
                  <article className="min-w-0">
                    <div
                      className="text-xs font-medium mb-1.5"
                      style={{ color: 'var(--text-muted)' }}
                    >
                      LightBot
                    </div>
                    <div
                      className="text-xs py-1.5 animate-pulse"
                      style={{ color: 'var(--text-muted)' }}
                    >
                      Thinking…
                    </div>
                  </article>
                )}

              {error && (
                <div
                  role="alert"
                  className="flex items-center justify-between gap-3 px-4 py-3 rounded-xl border text-sm"
                  style={{
                    backgroundColor: 'var(--bg-surface)',
                    borderColor: 'var(--status-error)',
                    color: 'var(--status-error)',
                  }}
                >
                  <span className="break-words">{error.message}</span>
                  <button
                    type="button"
                    onClick={onRetry}
                    className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-medium border shrink-0 cursor-pointer min-h-[32px]"
                    style={{
                      backgroundColor: 'var(--bg-elevated)',
                      borderColor: 'var(--border-subtle)',
                      color: 'var(--text-primary)',
                    }}
                  >
                    <RotateCcw className="w-3.5 h-3.5" aria-hidden="true" />
                    <span>Retry</span>
                  </button>
                </div>
              )}
            </div>
          )}
        </div>
      </div>

      {showJumpButton && messages.length > 0 && (
        <button
          type="button"
          onClick={() => scrollToBottom('smooth')}
          aria-label="Jump to latest messages"
          className="absolute bottom-4 right-5 inline-flex items-center gap-1.5 px-3 py-1.5 rounded-full text-xs font-medium border shadow-md cursor-pointer min-h-[34px]"
          style={{
            backgroundColor: 'var(--bg-surface)',
            borderColor: 'var(--border-strong)',
            color: 'var(--text-primary)',
          }}
        >
          <ArrowDown className="w-3.5 h-3.5" aria-hidden="true" />
          <span>Latest</span>
        </button>
      )}
    </main>
  );
}
