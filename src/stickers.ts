/**
 * Система стикеров WhisperNet.
 *
 * Стикеры хранятся локально на устройстве и передаются в чаты как URL на
 * встроенный эндпоинт `/api/sticker/<pack>/<file>`. Сервер отдаёт файл как
 * статический ассет — шифрование не требуется, потому что стикер — это
 * публичный образ, а не личное сообщение.
 *
 * Пачка стикеров — это директория в `DATA_DIR/stickers/<pack>/` с PNG-файлами
 * и файлом `manifest.json`:
 *   {
 *     "name": "Пакет названия",
 *     "emoji": "😀",
 *     "stickers": ["file1.png", "file2.png"]
 *   }
 */

export interface StickerPack {
  id: string;
  name: string;
  emoji: string;
  stickers: string[];
}

export const DEFAULT_PACKS: StickerPack[] = [
  {
    id: 'classic',
    name: 'Classic',
    emoji: '😀',
    stickers: [
      'smile.png', 'laugh.png', 'love.png', 'wow.png',
      'sad.png', 'angry.png', 'cool.png', 'party.png',
    ],
  },
  {
    id: 'reactions',
    name: 'Reactions',
    emoji: '👍',
    stickers: [
      'thumbsup.png', 'thumbsdown.png', 'clap.png', 'fire.png',
      'heart.png', 'laugh.png', 'surprised.png', 'sad.png',
    ],
  },
];

export function stickerUrl(packId: string, file: string): string {
  return `/api/sticker/${packId}/${encodeURIComponent(file)}`;
}
