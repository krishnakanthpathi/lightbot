import type { UIMessage } from 'ai';
import { MarkdownText } from './MarkdownText';
import { ThoughtBlock } from './ThoughtBlock';

export type LightBotMessage = UIMessage<{ model?: string }>;
export type LightBotPart = LightBotMessage['parts'][number];

interface MessagePartProps {
  part: LightBotPart;
  defaultThoughtsOpen: boolean;
}

/**
 * Antigravity-style modular message part renderer.
 * Future parts (tool calls, steps, artifacts) plug into this switch.
 */
export function MessagePart({ part, defaultThoughtsOpen }: MessagePartProps) {
  switch (part.type) {
    case 'reasoning':
      return (
        <ThoughtBlock
          text={part.text}
          isStreaming={part.state === 'streaming'}
          defaultOpen={defaultThoughtsOpen}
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
