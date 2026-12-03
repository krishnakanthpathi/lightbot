import { common, createLowlight } from 'lowlight';
import type { ReactNode } from 'react';

const lowlight = createLowlight(common);

export type HastRoot = ReturnType<typeof lowlight.highlight>;
export type HastNode = HastRoot['children'][number];

const LANGUAGE_ALIASES: Record<string, string> = {
  py: 'python',
  js: 'javascript',
  mjs: 'javascript',
  cjs: 'javascript',
  ts: 'typescript',
  tsx: 'typescript',
  jsx: 'javascript',
  sh: 'bash',
  zsh: 'bash',
  shell: 'bash',
  yml: 'yaml',
  rs: 'rust',
  md: 'markdown',
  htm: 'html',
};

export function languageFromPath(filePath: string): string | undefined {
  const base = filePath.split('/').pop() || filePath;
  const dot = base.lastIndexOf('.');
  if (dot < 0 || dot === base.length - 1) {
    return base.toLowerCase() === 'makefile' ? 'makefile' : undefined;
  }
  const ext = base.slice(dot + 1).toLowerCase();
  return LANGUAGE_ALIASES[ext] || ext;
}

export function renderHastNodes(nodes: HastNode[], prefix: string): ReactNode[] {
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

export function highlightCode(
  code: string,
  language?: string,
): { tree: HastRoot | null; detectedLang: string } {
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

/**
 * Highlight an array of code lines together so multi-line tokens (comments, strings)
 * stay accurate, then split the highlighted HAST spans back into one ReactNode per line.
 */
export function highlightLines(lines: string[], language?: string): ReactNode[] {
  if (lines.length === 0) return [];
  const joined = lines.join('\n');
  const { tree } = highlightCode(joined, language);
  if (!tree) {
    return lines.map((line) => line);
  }

  const perLine: ReactNode[][] = [[]];
  let tokenCounter = 0;

  const walk = (nodes: HastNode[], activeClasses: string[]) => {
    for (const node of nodes) {
      if (node.type === 'text') {
        const parts = node.value.split('\n');
        for (let i = 0; i < parts.length; i += 1) {
          if (i > 0) {
            perLine.push([]);
          }
          const segment = parts[i];
          if (!segment) continue;
          const currentLine = perLine[perLine.length - 1];
          if (activeClasses.length > 0) {
            currentLine.push(
              <span key={`tok-${tokenCounter++}`} className={activeClasses.join(' ')}>
                {segment}
              </span>,
            );
          } else {
            currentLine.push(segment);
          }
        }
      } else if (node.type === 'element') {
        const nodeClasses = Array.isArray(node.properties?.className)
          ? node.properties.className.map(String)
          : [];
        walk(node.children as HastNode[], [...activeClasses, ...nodeClasses]);
      }
    }
  };

  walk(tree.children, []);

  return lines.map((raw, idx) => {
    const rendered = perLine[idx];
    if (!rendered || rendered.length === 0) {
      return raw.length === 0 ? ' ' : raw;
    }
    return rendered;
  });
}

/** Trim middle of long directory paths cleanly, matching Antigravity's `...eb/src/components` format. */
export function formatPathDirectory(filePath: string, maxChars = 26): { name: string; dir: string } {
  const parts = filePath.split('/');
  const name = parts.pop() || filePath;
  const fullDir = parts.join('/');
  if (!fullDir) {
    return { name, dir: '' };
  }
  if (fullDir.length <= maxChars) {
    return { name, dir: fullDir };
  }
  return {
    name,
    dir: `…${fullDir.slice(-(maxChars - 1))}`,
  };
}
