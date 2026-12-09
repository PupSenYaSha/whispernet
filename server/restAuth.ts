import bcrypt from 'bcryptjs';
import { createUser, getUserByNickname } from './database.js';
import { issueUploadToken } from './uploadTokens.js';

export async function restAuthRegister(req: any, reply: any) {
  const { nickname, password, deviceId } = req.body as { nickname?: string; password?: string; deviceId?: string };
  if (!nickname || !password || !deviceId) {
    return reply.code(400).send({ error: 'nickname, password and deviceId required' });
  }
  const cleanNick = nickname.trim().replace(/\s+/g, '_').slice(0, 32);
  const cleanPass = password.slice(0, 128);
  const existing = await getUserByNickname(cleanNick);
  if (existing) {
    return reply.code(409).send({ error: 'nickname_taken' });
  }
  const created = await createUser(cleanNick, cleanPass, undefined);
  if (!created) {
    return reply.code(500).send({ error: 'create_failed' });
  }
  const user = await getUserByNickname(cleanNick);
  if (!user) {
    return reply.code(500).send({ error: 'user_not_found' });
  }
  return { userId: user.id, uploadToken: issueUploadToken(user.id) };
}

export async function restAuthLogin(req: any, reply: any) {
  const { nickname, password } = req.body as { nickname?: string; password?: string };
  if (!nickname || !password) {
    return reply.code(400).send({ error: 'nickname and password required' });
  }
  const user = await getUserByNickname(nickname.trim().slice(0, 32));
  if (!user) {
    return reply.code(401).send({ error: 'bad_credentials' });
  }
  const ok = await bcrypt.compare(password, user.passwordHash).catch(() => false);
  if (!ok) {
    return reply.code(401).send({ error: 'bad_credentials' });
  }
  return { userId: user.id, uploadToken: issueUploadToken(user.id), nickname: user.nickname };
}
