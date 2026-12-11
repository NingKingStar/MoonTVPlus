/* eslint-disable no-console,@typescript-eslint/no-explicit-any */

import { NextRequest, NextResponse } from 'next/server';

import { getConfig, refineConfig } from '@/lib/config';
import { fetchConfigSubscription } from '@/lib/config-subscription';
import { db, getStorage } from '@/lib/db';
import { EmailService } from '@/lib/email.service';
import {
  FavoriteUpdate,
  getBatchFavoriteUpdateEmailTemplate,
} from '@/lib/email.templates';
import { fetchVideoDetail } from '@/lib/fetchVideoDetail';
import {
  getLastGlobalLiveRefreshTime,
  getLiveRefreshIntervalHours,
  refreshLiveChannels,
  setLastGlobalLiveRefreshTime,
} from '@/lib/live';
import { SearchResult } from '@/lib/types';
import { accountHeroSnapshotStatus, refreshHeroChart } from '@/lib/home-hero-ranking';

export const runtime = 'nodejs';

// 内存中记录最后执行时间（毫秒时间戳）
let lastExecutionTime = 0;
const COOLDOWN_MS = 10 * 60 * 1000; // 10分钟冷却时间

export async function GET(
  request: NextRequest,
  { params }: { params: { password: string } }
) {

  const cronPassword = process.env.CRON_PASSWORD;
  if (!cronPassword) {
    // 不再回退到任何内置默认口令：未配置时直接关闭该端点，
    // 避免用可猜测的固定口令触发定时任务（收藏/播放记录更新、直播源刷新等）。
    console.warn(
      '[cron] CRON_PASSWORD is not set; /api/cron is disabled. Set CRON_PASSWORD to enable it.'
    );
    return NextResponse.json(
      { success: false, message: 'Cron disabled: CRON_PASSWORD is not set' },
      { status: 503 }
    );
  }

  if (params.password !== cronPassword) {
    return NextResponse.json(
      { success: false, message: 'Unauthorized' },
      { status: 401 }
    );
  }

  const query = request.nextUrl.searchParams;
  if (query.get('scope') === 'hero' || query.get('job') === 'home-hero') {
    const headers = { 'Cache-Control': 'private, no-store' };
    try {
      await refreshHeroChart();
      const snapshot = await accountHeroSnapshotStatus();
      const current = snapshot.day === new Date().toISOString().slice(0, 10);
      return NextResponse.json({ current, ...snapshot }, { status: current ? 200 : 503, headers });
    } catch {
      return NextResponse.json({ current: false, error: 'Hero chart refresh failed' }, { status: 503, headers });
    }
  }

  // 检查冷却时间
  const now = Date.now();
  const timeSinceLastExecution = now - lastExecutionTime;

  if (lastExecutionTime > 0 && timeSinceLastExecution < COOLDOWN_MS) {
    const remainingSeconds = Math.ceil((COOLDOWN_MS - timeSinceLastExecution) / 1000);
    const remainingMinutes = Math.floor(remainingSeconds / 60);
    const seconds = remainingSeconds % 60;

    console.log(`Cron job skipped: cooldown period active. Remaining: ${remainingMinutes}m ${seconds}s`);

    return NextResponse.json({
      success: false,
      message: 'Cron job is in cooldown period',
      remainingSeconds,
      nextAvailableTime: new Date(lastExecutionTime + COOLDOWN_MS).toISOString(),
      timestamp: new Date().toISOString(),
    }, { status: 429 });
  }

  try {
    console.log('Cron job triggered:', new Date().toISOString());

    // 更新最后执行时间
    lastExecutionTime = now;

    // 环境变量控制是否等待定时任务完全结束后再返回响应（默认 false）
    // 用于防止 Vercel 等平台杀后台进程
    const waitForCompletion = process.env.CRON_WAIT_FOR_COMPLETION === 'true';

    if (waitForCompletion) {
      // 等待定时任务完成后再返回 200
      await cronJob();
      return NextResponse.json({
        success: true,
        message: 'Cron job executed successfully',
        timestamp: new Date().toISOString(),
      });
    } else {
      // 立即返回 202，定时任务在后台执行
      cronJob();
      return NextResponse.json({
        success: true,
        message: 'Cron job accepted and running in background',
        timestamp: new Date().toISOString(),
      }, { status: 202 });
    }
  } catch (error) {
    console.error('Cron job failed:', error);

    return NextResponse.json(
      {
        success: false,
        message: 'Cron job failed',
        error: error instanceof Error ? error.message : 'Unknown error',
        timestamp: new Date().toISOString(),
      },
      { status: 500 }
    );
  }
}

async function cronJob() {
  // 先刷新配置，确保其他任务使用最新配置
  await refreshConfig();

  // 其余任务并行执行
  await Promise.all([
    refreshHeroChart().catch(() => console.warn('[cron] Hero chart refresh failed')),
    refreshAllLiveChannels(),
    refreshRecordAndFavorites(),
  ]);
}

async function refreshAllLiveChannels() {
  const config = await getConfig();
  const refreshIntervalHours = getLiveRefreshIntervalHours(config.LiveRefreshIntervalHours);
  const lastRefreshTime = getLastGlobalLiveRefreshTime();
  const now = Date.now();
  const intervalMs = refreshIntervalHours * 60 * 60 * 1000;
  const timeSinceLastRefresh = now - lastRefreshTime;

  if (lastRefreshTime > 0 && timeSinceLastRefresh < intervalMs) {
    const remainingHours = Math.ceil((intervalMs - timeSinceLastRefresh) / (60 * 60 * 1000));
    console.log(`跳过刷新电视直播：距离上次刷新仅 ${Math.floor(timeSinceLastRefresh / (60 * 60 * 1000))} 小时，还需等待 ${remainingHours} 小时`);
    return;
  }

  // 并发刷新所有启用的直播源
  const refreshPromises = (config.LiveConfig || [])
    .filter(liveInfo => !liveInfo.disabled)
    .map(async (liveInfo) => {
      try {
        const nums = await refreshLiveChannels(liveInfo);
        liveInfo.channelNumber = nums;
      } catch (error) {
        console.error(`刷新直播源失败 [${liveInfo.name || liveInfo.key}]:`, error);
        liveInfo.channelNumber = 0;
      }
    });

  // 等待所有刷新任务完成
  await Promise.all(refreshPromises);

  setLastGlobalLiveRefreshTime(Date.now());

  // 保存配置
  await db.saveAdminConfig(config);
}

async function refreshConfig() {
  let config = await getConfig();
  if (config && config.ConfigSubscribtion && config.ConfigSubscribtion.URL && config.ConfigSubscribtion.AutoUpdate) {
    try {
      const response = await fetchConfigSubscription(
        config.ConfigSubscribtion.URL,
        config.ConfigSubscribtion.Proxy
      );

      if (!response.ok) {
        throw new Error(`请求失败: ${response.status} ${response.statusText}`);
      }

      const configContent = await response.text();

      // 对 configContent 进行 base58 解码
      let decodedContent;
      try {
        const bs58 = (await import('bs58')).default;
        const decodedBytes = bs58.decode(configContent);
        decodedContent = new TextDecoder().decode(decodedBytes);
      } catch (decodeError) {
        console.warn('Base58 解码失败:', decodeError);
        throw decodeError;
      }

      try {
        JSON.parse(decodedContent);
      } catch (e) {
        throw new Error('配置文件格式错误，请检查 JSON 语法');
      }
      config.ConfigFile = decodedContent;
      config.ConfigSubscribtion.LastCheck = new Date().toISOString();
      config = refineConfig(config);
      await db.saveAdminConfig(config);

      // 清除短剧视频源缓存（因为配置文件可能包含新的视频源）
      try {
        await db.deleteGlobalValue('duanju');
        console.log('已清除短剧视频源缓存');
      } catch (error) {
        console.error('清除短剧视频源缓存失败:', error);
        // 不影响主流程，继续执行
      }
    } catch (e) {
      console.error('刷新配置失败:', e);
    }
  } else {
    console.log('跳过刷新：未配置订阅地址或自动更新');
  }
}

async function refreshRecordAndFavorites() {
  try {
    const users = await db.getAllUsers();
    if (process.env.USERNAME && !users.includes(process.env.USERNAME)) {
      users.push(process.env.USERNAME);
    }

    // 直播源不参与播放记录/收藏刷新
    const shouldSkipSource = (source: string): boolean =>
      source.startsWith('live');

    // 函数级缓存：key 为 `${source}+${id}`，值为 Promise<VideoDetail | null>
    const detailCache = new Map<string, Promise<SearchResult | null>>();

    // 获取详情 Promise（带缓存和错误处理）
    const getDetail = async (
      source: string,
      id: string,
      fallbackTitle: string
    ): Promise<SearchResult | null> => {
      const key = `${source}+${id}`;
      let promise = detailCache.get(key);
      if (!promise) {
        // 立即缓存Promise，避免并发时的竞态条件
        promise = fetchVideoDetail({
          source,
          id,
          fallbackTitle: fallbackTitle.trim(),
        })
          .then((detail) => {
            return detail;
          })
          .catch((err) => {
            console.error(`获取视频详情失败 (${source}+${id}):`, err);
            // 失败时从缓存中移除，下次可以重试
            detailCache.delete(key);
            return null;
          });
        detailCache.set(key, promise);
      }
      return promise;
    };

    // 处理单个用户的函数
    const processUser = async (user: string) => {
      console.log(`开始处理用户: ${user}`);
      const storage = getStorage();

      // 播放记录
      try {
        const playRecords = await db.getAllPlayRecords(user);
        const totalRecords = Object.keys(playRecords).length;
        let processedRecords = 0;

        for (const [key, record] of Object.entries(playRecords)) {
          try {
            const [source, id] = key.split('+');
            if (!source || !id) {
              console.warn(`跳过无效的播放记录键: ${key}`);
              continue;
            }

            // 检查是否应该跳过该源
            if (shouldSkipSource(source)) {
              console.log(`跳过播放记录 (源被过滤): ${key}`);
              processedRecords++;
              continue;
            }

            const detail = await getDetail(source, id, record.title);
            if (!detail) {
              console.warn(`跳过无法获取详情的播放记录: ${key}`);
              continue;
            }

            const episodeCount = detail.episodes?.length || 0;
            if (episodeCount > 0 && episodeCount !== record.total_episodes) {
              // 计算新增的剧集数量
              const newEpisodesCount = episodeCount > record.total_episodes
                ? episodeCount - record.total_episodes
                : 0;

              // 如果有新增剧集，累加到现有的 new_episodes 字段
              const updatedNewEpisodes = (record.new_episodes || 0) + newEpisodesCount;

              await db.savePlayRecord(user, source, id, {
                title: detail.title || record.title,
                source_name: record.source_name,
                cover: detail.poster || record.cover,
                index: record.index,
                total_episodes: episodeCount,
                play_time: record.play_time,
                year: detail.year || record.year,
                total_time: record.total_time,
                save_time: record.save_time,
                search_title: record.search_title,
                new_episodes: updatedNewEpisodes > 0 ? updatedNewEpisodes : undefined,
                is_anime: record.is_anime,
                is_duanju: record.is_duanju,
              });
              console.log(
                `更新播放记录: ${record.title} (${record.total_episodes} -> ${episodeCount}, 新增 ${newEpisodesCount} 集)`
              );
            }

            processedRecords++;
          } catch (err) {
            console.error(`处理播放记录失败 (${key}):`, err);
            // 继续处理下一个记录
          }
        }

        console.log(`播放记录处理完成: ${processedRecords}/${totalRecords}`);
      } catch (err) {
        console.error(`获取用户播放记录失败 (${user}):`, err);
      }

      // 收藏
      try {
        let favorites = await db.getAllFavorites(user);
        favorites = Object.fromEntries(
          Object.entries(favorites).filter(([_, fav]) => fav.origin !== 'live')
        );
        const totalFavorites = Object.keys(favorites).length;
        let processedFavorites = 0;
        const now = Date.now();
        const userUpdates: FavoriteUpdate[] = []; // 收集该用户的所有更新

        for (const [key, fav] of Object.entries(favorites)) {
          try {
            const [source, id] = key.split('+');
            if (!source || !id) {
              console.warn(`跳过无效的收藏键: ${key}`);
              continue;
            }

            // 检查是否应该跳过该源
            if (shouldSkipSource(source)) {
              console.log(`跳过收藏 (源被过滤): ${key}`);
              processedFavorites++;
              continue;
            }

            const favDetail = await getDetail(source, id, fav.title);
            if (!favDetail) {
              console.warn(`跳过无法获取详情的收藏: ${key}`);
              continue;
            }

            const favEpisodeCount = favDetail.episodes?.length || 0;
            if (favEpisodeCount > 0 && favEpisodeCount !== fav.total_episodes) {
              await db.saveFavorite(user, source, id, {
                title: favDetail.title || fav.title,
                source_name: fav.source_name,
                cover: favDetail.poster || fav.cover,
                year: favDetail.year || fav.year,
                total_episodes: favEpisodeCount,
                save_time: fav.save_time,
                search_title: fav.search_title,
              });
              console.log(
                `更新收藏: ${fav.title} (${fav.total_episodes} -> ${favEpisodeCount})`
              );

              // 创建通知
              const notification = {
                id: `fav_update_${source}_${id}_${now}`,
                type: 'favorite_update' as const,
                title: '收藏更新',
                message: `《${fav.title}》有新集数更新！从 ${fav.total_episodes} 集更新到 ${favEpisodeCount} 集`,
                timestamp: now,
                read: false,
                metadata: {
                  source,
                  id,
                  title: fav.title,
                  old_episodes: fav.total_episodes,
                  new_episodes: favEpisodeCount,
                },
              };

              await storage.addNotification(user, notification);
              console.log(`已为用户 ${user} 创建收藏更新通知: ${fav.title}`);

              // 收集更新信息用于邮件
              const siteUrl = process.env.NEXT_PUBLIC_SITE_URL || 'http://localhost:3000';
              const playUrl = `${siteUrl}/play?source=${source}&id=${id}&title=${encodeURIComponent(fav.title)}`;
              userUpdates.push({
                title: fav.title,
                oldEpisodes: fav.total_episodes,
                newEpisodes: favEpisodeCount,
                url: playUrl,
                cover: favDetail.poster || fav.cover,
              });
            }

            processedFavorites++;
          } catch (err) {
            console.error(`处理收藏失败 (${key}):`, err);
            // 继续处理下一个收藏
          }
        }

        console.log(`收藏处理完成: ${processedFavorites}/${totalFavorites}`);

        // 如果有更新，异步发送汇总邮件（不阻塞主流程）
        if (userUpdates.length > 0) {
          (async () => {
            try {
              const userEmail = storage.getUserEmail ? await storage.getUserEmail(user) : null;
              const emailNotifications = storage.getEmailNotificationPreference
                ? await storage.getEmailNotificationPreference(user)
                : false;

              if (userEmail && emailNotifications) {
                const config = await getConfig();
                const emailConfig = config?.EmailConfig;

                if (emailConfig?.enabled) {
                  const siteUrl = process.env.NEXT_PUBLIC_SITE_URL || 'http://localhost:3000';
                  const siteName = config?.SiteConfig?.SiteName || 'MoonTVPlus';

                  await EmailService.send(emailConfig, {
                    to: userEmail,
                    subject: `📺 收藏更新汇总 - ${userUpdates.length} 部影片有更新`,
                    html: getBatchFavoriteUpdateEmailTemplate(
                      user,
                      userUpdates,
                      siteUrl,
                      siteName
                    ),
                  });

                  console.log(`邮件汇总已发送至: ${userEmail} (${userUpdates.length} 个更新)`);
                }
              }
            } catch (emailError) {
              console.error(`发送邮件汇总失败 (${user}):`, emailError);
            }
          })().catch(err => console.error(`邮件发送异步任务失败 (${user}):`, err));
        }
      } catch (err) {
        console.error(`获取用户收藏失败 (${user}):`, err);
      }
    };

    // 分批并行处理用户，避免并发过高
    // 可通过环境变量 CRON_USER_BATCH_SIZE 配置批处理大小，默认为 3
    const BATCH_SIZE = parseInt(process.env.CRON_USER_BATCH_SIZE || '3', 10);
    for (let i = 0; i < users.length; i += BATCH_SIZE) {
      const batch = users.slice(i, i + BATCH_SIZE);
      console.log(`处理用户批次 ${Math.floor(i / BATCH_SIZE) + 1}/${Math.ceil(users.length / BATCH_SIZE)}: ${batch.join(', ')}`);
      await Promise.all(batch.map(user => processUser(user)));
    }

    console.log('刷新播放记录/收藏任务完成');
  } catch (err) {
    console.error('刷新播放记录/收藏任务启动失败', err);
  }
}
