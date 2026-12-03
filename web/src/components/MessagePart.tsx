import { isDynamicToolUIPart, isToolUIPart, type UIMessage } from 'ai';
import { memo } from 'react';
import type { TurnFileChanges } from '../types/changes';
import { MarkdownText } from './MarkdownText';
import { QuestionBox } from './QuestionBox';
import { ThoughtBlock } from './ThoughtBlock';
import { ToolCallBlock } from './ToolCallBlock';

export type LightBotMessage = UIMessage<
  { model?: string },
  { 'file-changes': TurnFileChanges }
>;
export type LightBotPart = LightBotMessage['parts'][number];

interface MessagePartProps {
  part: LightBotPart;
  defaultThoughtsOpen: boolean;
  forceThoughtsOpen: boolean;
  isMessageStreaming: boolean;
  onApproveTool?: (approvalId: string, approved: boolean) => void;
  onAnswerQuestion?: (toolCallId: string, output: unknown) => void;
}

/**
 * Modular message part renderer for reasoning, markdown text, and dynamic/static tool calls.
 */
export const MessagePart = memo(function MessagePart({
  part,
  defaultThoughtsOpen,
  forceThoughtsOpen,
  isMessageStreaming,
  onApproveTool,
  onAnswerQuestion,
}: MessagePartProps) {
  if (isDynamicToolUIPart(part) || isToolUIPart(part)) {
    const toolName =
      ('toolName' in part && typeof part.toolName === 'string' && part.toolName) ||
      part.type.replace(/^tool-/, '');
    if (toolName === 'ask_question') {
      return <QuestionBox part={part} onSubmitAnswer={onAnswerQuestion} />;
    }
    return (
      <ToolCallBlock
        part={part}
        defaultOpen={forceThoughtsOpen}
        onApproveTool={onApproveTool}
      />
    );
  }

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
          isStreaming={part.state === 'streaming' && isMessageStreaming}
        />
      );
    default:
      return null;
  }
});
