import type { FileUIPart } from 'ai';

const MAX_IMAGE_DIM = 1600;
const RESIZE_THRESHOLD_BYTES = 1_200_000;

function readAsDataUrl(file: Blob): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => {
      if (typeof reader.result === 'string') {
        resolve(reader.result);
      } else {
        reject(new Error('Failed reading image file'));
      }
    };
    reader.onerror = () => reject(reader.error ?? new Error('Failed reading image file'));
    reader.readAsDataURL(file);
  });
}

function loadImage(src: string): Promise<HTMLImageElement> {
  return new Promise((resolve, reject) => {
    const img = new Image();
    img.onload = () => resolve(img);
    img.onerror = () => reject(new Error('Failed decoding image'));
    img.src = src;
  });
}

async function compressLargeImage(file: File, rawDataUrl: string): Promise<{ url: string; mediaType: string }> {
  const mime = file.type || 'image/png';
  if (file.size <= RESIZE_THRESHOLD_BYTES || mime === 'image/gif' || mime === 'image/svg+xml') {
    return { url: rawDataUrl, mediaType: mime };
  }
  try {
    const img = await loadImage(rawDataUrl);
    const maxSide = Math.max(img.naturalWidth, img.naturalHeight);
    const scale = maxSide > MAX_IMAGE_DIM ? MAX_IMAGE_DIM / maxSide : 1;
    const targetW = Math.max(1, Math.round(img.naturalWidth * scale));
    const targetH = Math.max(1, Math.round(img.naturalHeight * scale));

    const canvas = document.createElement('canvas');
    canvas.width = targetW;
    canvas.height = targetH;
    const ctx = canvas.getContext('2d');
    if (!ctx) {
      return { url: rawDataUrl, mediaType: mime };
    }
    ctx.drawImage(img, 0, 0, targetW, targetH);
    const outMime = mime === 'image/png' ? 'image/webp' : 'image/jpeg';
    const resized = canvas.toDataURL(outMime, 0.88);
    if (resized.length < rawDataUrl.length) {
      return { url: resized, mediaType: outMime };
    }
  } catch {
    // Fall back to original image if canvas decoding is unavailable
  }
  return { url: rawDataUrl, mediaType: mime };
}

export async function readImageFilesAsParts(
  files: FileList | File[],
): Promise<{ parts: FileUIPart[]; rejected: number }> {
  const list = Array.from(files);
  const parts: FileUIPart[] = [];
  let rejected = 0;

  for (const file of list) {
    if (!file.type.startsWith('image/')) {
      rejected += 1;
      continue;
    }
    const rawUrl = await readAsDataUrl(file);
    const { url, mediaType } = await compressLargeImage(file, rawUrl);
    parts.push({
      type: 'file',
      mediaType,
      filename: file.name || 'image',
      url,
    });
  }
  return { parts, rejected };
}

export function pickSupportedAudioMimeType(): string {
  if (typeof MediaRecorder === 'undefined' || typeof MediaRecorder.isTypeSupported !== 'function') {
    return '';
  }
  const candidates = [
    'audio/webm;codecs=opus',
    'audio/webm',
    'audio/mp4',
    'audio/ogg;codecs=opus',
    'audio/ogg',
  ];
  return candidates.find((c) => MediaRecorder.isTypeSupported(c)) ?? '';
}

export function formatDuration(seconds: number): string {
  const mins = Math.floor(seconds / 60);
  const secs = seconds % 60;
  return `${mins}:${secs.toString().padStart(2, '0')}`;
}
