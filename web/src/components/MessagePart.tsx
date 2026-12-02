import type { UIMessage } from 'ai';
import { MarkdownText } from './MarkdownText';
import { ThoughtBlock } from './ThoughtBlock';

export type LightBotMessage = UIMessage<{ model?: string }>;
export type LightBotPart = LightBotMessage['parts'][number];

interface MessagePartProps {
  part: LightBotPart;
  defaultThoughtsOpen: boolean;
  forceThoughtsOpen: boolean;
  isMessageStreaming: boolean;
}

/**
 * Antigravity-style modular message part renderer.
 * Future parts (tool calls, steps, artifacts) plug into this switch.
 */
export function MessagePart({
  part,
  defaultThoughtsOpen,
  forceThoughtsOpen,
  isMessageStreaming,
}: MessagePartProps) {
  switch (part.type) {
    case 'reasoning':
      return (
        <ThoughtBlock
          text={part.text}
          isStreaming={part.state === 'streaming' && isMessageStreaming}
          defaultOpen={defaultThoughtsOpen}
          forceOpen={forceThoughtsOpen}
        />
      );
    case 'text':
      return (
        <MarkdownText
          text={part.text}
          isStreaming={part.state === 'streaming'}
        />
      );
    default:
      return null;
  }
}
