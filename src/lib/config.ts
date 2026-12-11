/* eslint-disable @typescript-eslint/no-explicit-any, no-console, @typescript-eslint/no-non-null-assertion */

import { db } from '@/lib/db';
import { normalizeApiBaseUrl } from '@/lib/url';

import { AdminConfig } from './admin.types';
import { fetchConfigSubscription } from './config-subscription';
import { setServerTmdbImageBaseUrl } from './tmdb-image-base';

// 内置弹幕源（可选）：由部署方通过环境变量指定自己的 danmu_api，
// 不再内置任何第三方个人部署；未配置时相关分支回退到自定义地址。
const BUILTIN_DANMAKU_API_BASE =
  process.env.BUILTIN_DANMAKU_API_BASE?.trim() || '';
const BUILTIN_DANMAKU_API_TOKEN =
  process.env.BUILTIN_DANMAKU_API_TOKEN?.trim() || '';
const DEFAULT_LIVE_REFRESH_INTERVAL_HOURS = 12;
const DEFAULT_TMDB_IMAGE_BASE_URL = 'https://image.tmdb.org';

function normalizeLiveRefreshIntervalHours(
  refreshIntervalHours?: number
): number {
  const normalizedInterval = Number(refreshIntervalHours);

  if (!Number.isFinite(normalizedInterval) || normalizedInterval <= 0) {
    return DEFAULT_LIVE_REFRESH_INTERVAL_HOURS;
  }

  return Math.floor(normalizedInterval);
}

export interface ApiSite {
  weight?: number;
  key: string;
  api: string;
  name: string;
  detail?: string;
  proxyMode?: boolean;
}

export interface LiveCfg {
  name: string;
  url: string;
  ua?: string;
  epg?: string; // 节目单
}

interface ConfigFileStruct {
  cache_time?: number;
  api_site?: {
    [key: string]: ApiSite;
  };
  custom_category?: {
    name?: string;
    type: 'movie' | 'tv';
    query: string;
  }[];
  lives?: {
    [key: string]: LiveCfg;
  };
  special_source_apis?: string[];
  specialSourceApis?: string[];
}

export const API_CONFIG = {
  search: {
    path: '?ac=videolist&wd=',
    pagePath: '?ac=videolist&wd={query}&pg={page}',
    headers: {
      'User-Agent':
        'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/122.0.0.0 Safari/537.36',
      Accept: 'application/json',
    },
  },
  detail: {
    path: '?ac=videolist&ids=',
    headers: {
      'User-Agent':
        'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/122.0.0.0 Safari/537.36',
      Accept: 'application/json',
    },
  },
};

// 在模块加载时根据环境决定配置来源
let cachedConfig: AdminConfig;
let configInitPromise: Promise<AdminConfig> | null = null;

// 从配置文件文本里读 special_source_apis（兼容驼峰写法）
function readSpecialSourceApisFromFile(configFile?: string): string[] {
  if (!configFile) {
    return [];
  }
  try {
    const parsed = JSON.parse(configFile) as ConfigFileStruct;
    const list = Array.isArray(parsed.special_source_apis)
      ? parsed.special_source_apis
      : Array.isArray(parsed.specialSourceApis)
      ? parsed.specialSourceApis
      : [];
    return list.filter((key): key is string => typeof key === 'string');
  } catch (e) {
    return [];
  }
}

// 从配置文件补充管理员配置
export function refineConfig(adminConfig: AdminConfig): AdminConfig {
  let fileConfig: ConfigFileStruct;
  try {
    fileConfig = JSON.parse(adminConfig.ConfigFile) as ConfigFileStruct;
  } catch (e) {
    fileConfig = {} as ConfigFileStruct;
  }

  // 合并文件中的源信息
  const apiSitesFromFile = Object.entries(fileConfig.api_site || []);
  const currentApiSites = new Map(
    (adminConfig.SourceConfig || []).map((s) => [s.key, s])
  );

  apiSitesFromFile.forEach(([key, site]) => {
    const existingSource = currentApiSites.get(key);
    if (existingSource) {
      // 如果已存在，只覆盖 name、api、detail 和 from
      existingSource.name = site.name;
      existingSource.api = site.api;
      existingSource.detail = site.detail;
      existingSource.from = 'config';
    } else {
      // 如果不存在，创建新条目
      currentApiSites.set(key, {
        key,
        name: site.name,
        api: site.api,
        detail: site.detail,
        from: 'config',
        disabled: false,
      });
    }
  });

  // 检查现有源是否在 fileConfig.api_site 中，如果不在则标记为 custom
  const apiSitesFromFileKey = new Set(apiSitesFromFile.map(([key]) => key));
  currentApiSites.forEach((source) => {
    if (!apiSitesFromFileKey.has(source.key)) {
      source.from = 'custom';
    }
  });

  // 将 Map 转换回数组
  adminConfig.SourceConfig = Array.from(currentApiSites.values());

  const specialApisFromFile = Array.isArray(fileConfig.special_source_apis)
    ? fileConfig.special_source_apis
    : Array.isArray(fileConfig.specialSourceApis)
    ? fileConfig.specialSourceApis
    : undefined;
  if (specialApisFromFile) {
    const sourceKeys = new Set(adminConfig.SourceConfig.map((source) => source.key));
    adminConfig.SpecialSourceApis = Array.from(new Set(specialApisFromFile)).filter((key) =>
      sourceKeys.has(key)
    );
  }

  // 覆盖 CustomCategories
  const customCategoriesFromFile = fileConfig.custom_category || [];
  const currentCustomCategories = new Map(
    (adminConfig.CustomCategories || []).map((c) => [c.query + c.type, c])
  );

  customCategoriesFromFile.forEach((category) => {
    const key = category.query + category.type;
    const existedCategory = currentCustomCategories.get(key);
    if (existedCategory) {
      existedCategory.name = category.name;
      existedCategory.query = category.query;
      existedCategory.type = category.type;
      existedCategory.from = 'config';
    } else {
      currentCustomCategories.set(key, {
        name: category.name,
        type: category.type,
        query: category.query,
        from: 'config',
        disabled: false,
      });
    }
  });

  // 检查现有 CustomCategories 是否在 fileConfig.custom_category 中，如果不在则标记为 custom
  const customCategoriesFromFileKeys = new Set(
    customCategoriesFromFile.map((c) => c.query + c.type)
  );
  currentCustomCategories.forEach((category) => {
    if (!customCategoriesFromFileKeys.has(category.query + category.type)) {
      category.from = 'custom';
    }
  });

  // 将 Map 转换回数组
  adminConfig.CustomCategories = Array.from(currentCustomCategories.values());

  const livesFromFile = Object.entries(fileConfig.lives || []);
  const currentLives = new Map(
    (adminConfig.LiveConfig || []).map((l) => [l.key, l])
  );
  livesFromFile.forEach(([key, site]) => {
    const existingLive = currentLives.get(key);
    if (existingLive) {
      existingLive.name = site.name;
      existingLive.url = site.url;
      existingLive.ua = site.ua;
      existingLive.epg = site.epg;
    } else {
      // 如果不存在，创建新条目
      currentLives.set(key, {
        key,
        name: site.name,
        url: site.url,
        ua: site.ua,
        epg: site.epg,
        channelNumber: 0,
        from: 'config',
        disabled: false,
      });
    }
  });

  // 检查现有 LiveConfig 是否在 fileConfig.lives 中，如果不在则标记为 custom
  const livesFromFileKeys = new Set(livesFromFile.map(([key]) => key));
  currentLives.forEach((live) => {
    if (!livesFromFileKeys.has(live.key)) {
      live.from = 'custom';
    }
  });

  // 将 Map 转换回数组
  adminConfig.LiveConfig = Array.from(currentLives.values());

  return adminConfig;
}

async function getInitConfig(
  configFile: string,
  subConfig: {
    URL: string;
    AutoUpdate: boolean;
    LastCheck: string;
    Proxy?: string;
  } = {
    URL: '',
    AutoUpdate: false,
    LastCheck: '',
    Proxy: process.env.CONFIG_SUBSCRIPTION_PROXY || '',
  }
): Promise<AdminConfig> {
  let cfgFile: ConfigFileStruct;

  // 拉取配置代理：配置订阅未设置时回退到环境变量 CONFIG_SUBSCRIPTION_PROXY
  if (!subConfig.Proxy) {
    subConfig.Proxy = process.env.CONFIG_SUBSCRIPTION_PROXY || '';
  }

  // 优先从环境变量读取订阅 URL
  const envSubUrl = process.env.CONFIG_SUBSCRIPTION_URL || '';

  if (envSubUrl) {
    try {
      const response = await fetchConfigSubscription(envSubUrl);
      if (response.ok) {
        const configContent = await response.text();
        const bs58 = (await import('bs58')).default;
        const decodedBytes = bs58.decode(configContent);
        const decodedContent = new TextDecoder().decode(decodedBytes);
        configFile = decodedContent;
        console.log('已从订阅 URL 获取配置');
      }
    } catch (e) {
      console.error('从订阅 URL 获取配置失败:', e);
    }
  }

  // 优先从环境变量读取配置
  const envConfig = process.env.INIT_CONFIG || '';
  const configSource = envConfig || configFile;

  try {
    cfgFile = JSON.parse(configSource) as ConfigFileStruct;
  } catch (e) {
    cfgFile = {} as ConfigFileStruct;
  }
  const hasCustomDanmakuEnv = Boolean(
    process.env.DANMAKU_API_BASE || process.env.DANMAKU_API_TOKEN
  );
  const adminConfig: AdminConfig = {
    ConfigFile: configSource,
    ConfigSubscribtion: subConfig,
    SiteConfig: {
      SiteName: process.env.NEXT_PUBLIC_SITE_NAME || 'MoonTVPlus',
      Announcement:
        process.env.ANNOUNCEMENT ||
        '本网站仅提供影视信息搜索服务，所有内容均来自第三方网站。本站不存储任何视频资源，不对任何内容的准确性、合法性、完整性负责。',
      AnnouncementDisplayMode:
        process.env.ANNOUNCEMENT_DISPLAY_MODE === 'every'
          ? 'every'
          : 'once',
      SearchDownstreamMaxPage:
        Number(process.env.NEXT_PUBLIC_SEARCH_MAX_PAGE) || 5,
      SiteInterfaceCacheTime: cfgFile.cache_time || 7200,
      DoubanProxyType:
        process.env.NEXT_PUBLIC_DOUBAN_PROXY_TYPE || 'cmliussss-cdn-tencent',
      DoubanProxy: process.env.NEXT_PUBLIC_DOUBAN_PROXY || '',
      DoubanImageProxyType:
        process.env.NEXT_PUBLIC_DOUBAN_IMAGE_PROXY_TYPE ||
        'cmliussss-cdn-tencent',
      DoubanImageProxy: process.env.NEXT_PUBLIC_DOUBAN_IMAGE_PROXY || '',
      DisableYellowFilter:
        process.env.NEXT_PUBLIC_DISABLE_YELLOW_FILTER === 'true',
      FluidSearch: process.env.NEXT_PUBLIC_FLUID_SEARCH !== 'false',
      // 弹幕配置
      DanmakuSourceType:
        hasCustomDanmakuEnv || !BUILTIN_DANMAKU_API_BASE ? 'custom' : 'builtin',
      DanmakuApiBase:
        process.env.DANMAKU_API_BASE ||
        (hasCustomDanmakuEnv || !BUILTIN_DANMAKU_API_BASE
          ? 'http://localhost:9321'
          : BUILTIN_DANMAKU_API_BASE),
      DanmakuApiToken:
        process.env.DANMAKU_API_TOKEN || BUILTIN_DANMAKU_API_TOKEN,
      DanmakuAutoLoadDefault: true,
      // TMDB配置
      TMDBApiKey: process.env.TMDB_API_KEY || '',
      TMDBProxy: process.env.TMDB_PROXY || '',
      TMDBReverseProxy: process.env.TMDB_REVERSE_PROXY || '',
      TMDBImageBaseUrl:
        process.env.TMDB_IMAGE_BASE_URL || DEFAULT_TMDB_IMAGE_BASE_URL,
      // 动漫/Bangumi配置
      BangumiDataSource:
        (process.env.NEXT_PUBLIC_BANGUMI_DATA_SOURCE as any) || 'direct',
      BangumiApiBaseUrl:
        process.env.BANGUMI_API_BASE_URL ||
        process.env.NEXT_PUBLIC_BANGUMI_API_BASE_URL ||
        'https://api.bgm.tv',
      BangumiImageBaseUrl:
        process.env.BANGUMI_IMAGE_BASE_URL ||
        process.env.NEXT_PUBLIC_BANGUMI_IMAGE_BASE_URL ||
        '',
      BangumiProxy: process.env.BANGUMI_PROXY || '',
      LiveChartProxy: process.env.LIVECHART_PROXY || '',
      // 本地设置云同步模式（全局）：off=关闭 manual=手动 auto=自动
      LocalSettingsSyncMode: 'off',
      // 评论功能开关
      EnableComments: false,
      EnableRegistration: false,
      RequireRegistrationInviteCode: false,
      RegistrationInviteCode: '',
      RegistrationRequireTurnstile: false,
      LoginRequireTurnstile: false,
      TurnstileSiteKey: '',
      TurnstileSecretKey: '',
      DefaultUserTags: [],
      // 流量统计配置
      AnalyticsEnabled: false,
      AnalyticsProvider: 'umami',
      AnalyticsScriptUrl: '',
      AnalyticsWebsiteId: '',
      AnalyticsCustomScript: '',
    },
    UserConfig: {
      Users: [],
    },
    SourceConfig: [],
    CustomCategories: [],
    LiveConfig: [],
    TelegramConfig: {
      enabled: process.env.TELEGRAM_BOT_ENABLED === 'true' || Boolean(process.env.TELEGRAM_BOT_TOKEN),
      botToken: process.env.TELEGRAM_BOT_TOKEN || '',
      botUsername: process.env.TELEGRAM_BOT_USERNAME || '',
      webhookSecret: process.env.TELEGRAM_WEBHOOK_SECRET || '',
      apiProxy: process.env.TELEGRAM_API_PROXY || '',
      apiBaseUrl: process.env.TELEGRAM_API_BASE_URL || '',
      loginEnabled: process.env.TELEGRAM_LOGIN_ENABLED !== 'false',
      bindingEnabled: process.env.TELEGRAM_BINDING_ENABLED !== 'false',
      registrationEnabled: process.env.TELEGRAM_REGISTRATION_ENABLED === 'true',
      notificationsEnabled: process.env.TELEGRAM_NOTIFICATIONS_ENABLED !== 'false',
      defaultNotifications: process.env.TELEGRAM_DEFAULT_NOTIFICATIONS !== 'false',
    },
    SpecialSourceApis: Array.isArray(cfgFile.special_source_apis)
      ? cfgFile.special_source_apis
      : Array.isArray(cfgFile.specialSourceApis)
      ? cfgFile.specialSourceApis
      : [],
    ClientAdSourceApis: [],
  };

  // 用户信息已迁移到新版数据库，不再填充 UserConfig.Users
  // 保持为空数组，避免与新版用户系统冲突
  adminConfig.UserConfig.Users = [];

  // 从配置文件中补充源信息
  Object.entries(cfgFile.api_site || []).forEach(([key, site]) => {
    adminConfig.SourceConfig.push({
      key: key,
      name: site.name,
      api: site.api,
      detail: site.detail,
      from: 'config',
      disabled: false,
    });
  });

  // 从配置文件中补充自定义分类信息
  cfgFile.custom_category?.forEach((category) => {
    adminConfig.CustomCategories.push({
      name: category.name || category.query,
      type: category.type,
      query: category.query,
      from: 'config',
      disabled: false,
    });
  });

  // 从配置文件中补充直播源信息
  Object.entries(cfgFile.lives || []).forEach(([key, live]) => {
    if (!adminConfig.LiveConfig) {
      adminConfig.LiveConfig = [];
    }
    adminConfig.LiveConfig.push({
      key,
      name: live.name,
      url: live.url,
      ua: live.ua,
      epg: live.epg,
      channelNumber: 0,
      from: 'config',
      disabled: false,
    });
  });

  return adminConfig;
}

export async function getConfig(): Promise<AdminConfig> {
  // 直接使用内存缓存
  if (cachedConfig) {
    return cachedConfig;
  }

  // 如果正在初始化，等待初始化完成
  if (configInitPromise) {
    return configInitPromise;
  }

  // 创建初始化 Promise
  configInitPromise = (async () => {
    const storageType = process.env.NEXT_PUBLIC_STORAGE_TYPE || 'localstorage';

    // localStorage 模式下直接从环境变量初始化
    if (storageType === 'localstorage') {
      console.log('localStorage 模式：从环境变量初始化配置');
      const adminConfig = await getInitConfig('');
      cachedConfig = configSelfCheck(adminConfig);
      configInitPromise = null;
      return cachedConfig;
    }

    // 读 db
    let adminConfig: AdminConfig | null = null;
    let dbReadFailed = false;
    try {
      adminConfig = await db.getAdminConfig();
    } catch (e) {
      console.error('获取管理员配置失败:', e);
      dbReadFailed = true;
    }

    // db 中无配置，执行一次初始化
    if (!adminConfig) {
      if (dbReadFailed) {
        // 数据库读取失败，使用默认配置但不保存，避免覆盖数据库
        console.warn('数据库读取失败，使用临时默认配置（不会保存到数据库）');
        adminConfig = await getInitConfig('');
      } else {
        // 数据库中确实没有配置，首次初始化并保存
        console.log('首次初始化配置');
        adminConfig = await getInitConfig('');
        await db.saveAdminConfig(adminConfig);
      }
    }

    adminConfig = configSelfCheck(adminConfig);
    cachedConfig = adminConfig;

    // 自动迁移用户（如果配置中有用户且V2存储支持）
    // 过滤掉站长后检查是否有需要迁移的用户
    const nonOwnerUsers = adminConfig.UserConfig.Users.filter(
      (u) => u.username !== process.env.USERNAME
    );
    if (!dbReadFailed && nonOwnerUsers.length > 0) {
      try {
        // 检查是否支持V2存储
        const storage = (db as any).storage;
        if (storage && typeof storage.createUserV2 === 'function') {
          console.log('检测到配置中有用户，开始自动迁移...');
          await db.migrateUsersFromConfig(adminConfig);
          // 迁移完成后，清空配置中的用户列表并保存
          adminConfig.UserConfig.Users = [];
          await db.saveAdminConfig(adminConfig);
          cachedConfig = adminConfig;
          console.log('用户自动迁移完成');
        }
      } catch (error) {
        console.error('自动迁移用户失败:', error);
        // 不影响主流程，继续执行
      }
    }

    // 清除初始化 Promise
    configInitPromise = null;
    return cachedConfig;
  })();

  return configInitPromise;
}

export function configSelfCheck(adminConfig: AdminConfig): AdminConfig {
  // 已下线的漫画 / 求片 / 网盘功能：历史配置原样留在存储中，但不进入运行时配置，
  // 也不会再通过后台接口回传（含网盘 Cookie、账号密码等敏感字段）。
  const legacyConfig = adminConfig as AdminConfig & {
    SuwayomiConfig?: unknown;
    NetDiskConfig?: unknown;
  };
  delete legacyConfig.SuwayomiConfig;
  delete legacyConfig.NetDiskConfig;
  if (adminConfig.SiteConfig) {
    const legacySite = adminConfig.SiteConfig as Record<string, unknown>;
    for (const key of [
      'PansouApiUrl',
      'PansouUsername',
      'PansouPassword',
      'PansouKeywordBlocklist',
      'EnableMovieRequest',
      'MovieRequestCooldown',
    ]) {
      delete legacySite[key];
    }
  }

  // 确保必要的属性存在和初始化
  if (!adminConfig.SiteConfig) {
    adminConfig.SiteConfig = {
      SiteName: 'MoonTVPlus',
      Announcement: '',
      SearchDownstreamMaxPage: 5,
      SiteInterfaceCacheTime: 7200,
      DoubanProxyType: 'cmliussss-cdn-tencent',
      DoubanProxy: '',
      DoubanImageProxyType: 'cmliussss-cdn-tencent',
      DoubanImageProxy: '',
      DisableYellowFilter: false,
      FluidSearch: true,
      DanmakuSourceType: BUILTIN_DANMAKU_API_BASE ? 'builtin' : 'custom',
      DanmakuApiBase: BUILTIN_DANMAKU_API_BASE || 'http://localhost:9321',
      DanmakuApiToken: BUILTIN_DANMAKU_API_TOKEN,
      DanmakuAutoLoadDefault: true,
      TMDBImageBaseUrl: DEFAULT_TMDB_IMAGE_BASE_URL,
      EnableComments: false,
      EnableRegistration: false,
      RequireRegistrationInviteCode: false,
      RegistrationInviteCode: '',
      RegistrationRequireTurnstile: false,
      LoginRequireTurnstile: false,
      TurnstileSiteKey: '',
      TurnstileSecretKey: '',
      DefaultUserTags: [],
    };
  }
  // 确保弹幕配置存在
  if (adminConfig.SiteConfig.DanmakuSourceType === undefined) {
    adminConfig.SiteConfig.DanmakuSourceType = 'custom';
  }
  if (!adminConfig.SiteConfig.DanmakuApiBase) {
    adminConfig.SiteConfig.DanmakuApiBase =
      adminConfig.SiteConfig.DanmakuSourceType === 'builtin' &&
      BUILTIN_DANMAKU_API_BASE
        ? BUILTIN_DANMAKU_API_BASE
        : 'http://localhost:9321';
  }
  if (!adminConfig.SiteConfig.DanmakuApiToken) {
    adminConfig.SiteConfig.DanmakuApiToken = BUILTIN_DANMAKU_API_TOKEN;
  }
  if (adminConfig.SiteConfig.DanmakuAutoLoadDefault === undefined) {
    adminConfig.SiteConfig.DanmakuAutoLoadDefault = true;
  }
  if (adminConfig.SiteConfig.LiveChartProxy === undefined) {
    adminConfig.SiteConfig.LiveChartProxy = process.env.LIVECHART_PROXY || '';
  }
  // 本地设置云同步模式兜底
  if (
    adminConfig.SiteConfig.LocalSettingsSyncMode !== 'manual' &&
    adminConfig.SiteConfig.LocalSettingsSyncMode !== 'auto'
  ) {
    adminConfig.SiteConfig.LocalSettingsSyncMode = 'off';
  }
  // 确保评论开关存在
  if (adminConfig.SiteConfig.EnableComments === undefined) {
    adminConfig.SiteConfig.EnableComments = false;
  }
  // 确保公告显示模式存在
  if (adminConfig.SiteConfig.AnnouncementDisplayMode === undefined) {
    adminConfig.SiteConfig.AnnouncementDisplayMode =
      process.env.ANNOUNCEMENT_DISPLAY_MODE === 'every' ? 'every' : 'once';
  }
  if (adminConfig.SiteConfig.EnableRegistration === undefined) {
    adminConfig.SiteConfig.EnableRegistration = false;
  }
  if (adminConfig.SiteConfig.RequireRegistrationInviteCode === undefined) {
    adminConfig.SiteConfig.RequireRegistrationInviteCode = false;
  }
  if (adminConfig.SiteConfig.RegistrationInviteCode === undefined) {
    adminConfig.SiteConfig.RegistrationInviteCode = '';
  }
  if (adminConfig.SiteConfig.RegistrationRequireTurnstile === undefined) {
    adminConfig.SiteConfig.RegistrationRequireTurnstile = false;
  }
  if (adminConfig.SiteConfig.LoginRequireTurnstile === undefined) {
    adminConfig.SiteConfig.LoginRequireTurnstile = false;
  }
  if (adminConfig.SiteConfig.TurnstileSiteKey === undefined) {
    adminConfig.SiteConfig.TurnstileSiteKey = '';
  }
  if (adminConfig.SiteConfig.TurnstileSecretKey === undefined) {
    adminConfig.SiteConfig.TurnstileSecretKey = '';
  }
  if (adminConfig.SiteConfig.DefaultUserTags === undefined) {
    adminConfig.SiteConfig.DefaultUserTags = [];
  }
  // 流量统计配置补全
  if (adminConfig.SiteConfig.AnalyticsEnabled === undefined) {
    adminConfig.SiteConfig.AnalyticsEnabled = false;
  }
  if (adminConfig.SiteConfig.AnalyticsProvider === undefined) {
    adminConfig.SiteConfig.AnalyticsProvider = 'umami';
  }
  if (adminConfig.SiteConfig.AnalyticsScriptUrl === undefined) {
    adminConfig.SiteConfig.AnalyticsScriptUrl = '';
  }
  if (adminConfig.SiteConfig.AnalyticsWebsiteId === undefined) {
    adminConfig.SiteConfig.AnalyticsWebsiteId = '';
  }
  if (adminConfig.SiteConfig.AnalyticsCustomScript === undefined) {
    adminConfig.SiteConfig.AnalyticsCustomScript = '';
  }
  if (!adminConfig.TelegramConfig) {
    adminConfig.TelegramConfig = {
      enabled: process.env.TELEGRAM_BOT_ENABLED === 'true' || Boolean(process.env.TELEGRAM_BOT_TOKEN),
      botToken: process.env.TELEGRAM_BOT_TOKEN || '',
      botUsername: process.env.TELEGRAM_BOT_USERNAME || '',
      webhookSecret: process.env.TELEGRAM_WEBHOOK_SECRET || '',
      apiProxy: process.env.TELEGRAM_API_PROXY || '',
      apiBaseUrl: process.env.TELEGRAM_API_BASE_URL || '',
      loginEnabled: process.env.TELEGRAM_LOGIN_ENABLED !== 'false',
      bindingEnabled: process.env.TELEGRAM_BINDING_ENABLED !== 'false',
      registrationEnabled: process.env.TELEGRAM_REGISTRATION_ENABLED === 'true',
      notificationsEnabled: process.env.TELEGRAM_NOTIFICATIONS_ENABLED !== 'false',
      defaultNotifications: process.env.TELEGRAM_DEFAULT_NOTIFICATIONS !== 'false',
    };
  }
  if (adminConfig.TelegramConfig.registrationEnabled === undefined) {
    adminConfig.TelegramConfig.registrationEnabled =
      process.env.TELEGRAM_REGISTRATION_ENABLED === 'true';
  }
  if (!adminConfig.UserConfig) {
    adminConfig.UserConfig = { Users: [] };
  }
  if (
    !adminConfig.UserConfig.Users ||
    !Array.isArray(adminConfig.UserConfig.Users)
  ) {
    adminConfig.UserConfig.Users = [];
  }
  if (!adminConfig.SourceConfig || !Array.isArray(adminConfig.SourceConfig)) {
    adminConfig.SourceConfig = [];
  }
  if (
    !adminConfig.CustomCategories ||
    !Array.isArray(adminConfig.CustomCategories)
  ) {
    adminConfig.CustomCategories = [];
  }
  if (!adminConfig.LiveConfig || !Array.isArray(adminConfig.LiveConfig)) {
    adminConfig.LiveConfig = [];
  }
  // 区分「老库没有这个字段」(undefined → 需从配置文件兜底补齐)
  // 与「后台显式清空」(空数组 → 尊重用户的选择，不再回填)
  const specialSourceApisWasAbsent = !Array.isArray(
    adminConfig.SpecialSourceApis
  );
  if (
    !adminConfig.SpecialSourceApis ||
    !Array.isArray(adminConfig.SpecialSourceApis)
  ) {
    adminConfig.SpecialSourceApis = [];
  }
  if (
    !adminConfig.ClientAdSourceApis ||
    !Array.isArray(adminConfig.ClientAdSourceApis)
  ) {
    adminConfig.ClientAdSourceApis = [];
  }
  adminConfig.LiveRefreshIntervalHours = normalizeLiveRefreshIntervalHours(
    adminConfig.LiveRefreshIntervalHours
  );

  // 用户信息已迁移到新版数据库
  // 这里只保留站长用户用于兼容性，其他用户从数据库读取
  const ownerUser = process.env.USERNAME;
  adminConfig.UserConfig.Users = [
    {
      username: ownerUser!,
      role: 'owner',
      banned: false,
    },
  ];

  // 采集源去重
  const seenSourceKeys = new Set<string>();
  adminConfig.SourceConfig = adminConfig.SourceConfig.filter((source) => {
    if (seenSourceKeys.has(source.key)) {
      return false;
    }
    seenSourceKeys.add(source.key);
    return true;
  });

  const validSourceKeys = new Set(adminConfig.SourceConfig.map((source) => source.key));
  // 配置文件是采集源的权威来源，special_source_apis 同理：**老库缺字段时**从 ConfigFile 补齐。
  // 只在字段缺失时回填——否则后台把特殊源全部取消勾选（存成空数组）后，
  // 每次 getConfig() 都会被配置文件又捞回来，等于关不掉。
  if (specialSourceApisWasAbsent) {
    adminConfig.SpecialSourceApis = readSpecialSourceApisFromFile(
      adminConfig.ConfigFile
    );
  }
  adminConfig.SpecialSourceApis = Array.from(
    new Set((adminConfig.SpecialSourceApis || []).filter((key) => validSourceKeys.has(key)))
  );
  adminConfig.ClientAdSourceApis = Array.from(
    new Set((adminConfig.ClientAdSourceApis || []).filter((key) => validSourceKeys.has(key)))
  );

  // 自定义分类去重
  const seenCustomCategoryKeys = new Set<string>();
  adminConfig.CustomCategories = adminConfig.CustomCategories.filter(
    (category) => {
      if (seenCustomCategoryKeys.has(category.query + category.type)) {
        return false;
      }
      seenCustomCategoryKeys.add(category.query + category.type);
      return true;
    }
  );

  // 直播源去重
  const seenLiveKeys = new Set<string>();
  adminConfig.LiveConfig = adminConfig.LiveConfig.filter((live) => {
    if (seenLiveKeys.has(live.key)) {
      return false;
    }
    seenLiveKeys.add(live.key);
    return true;
  });

  // API Base URL 统一去尾斜杠，避免拼接路径时出现 //
  const site = adminConfig.SiteConfig;
  if (site) {
    site.DoubanProxy = normalizeApiBaseUrl(site.DoubanProxy);
    site.DoubanImageProxy = normalizeApiBaseUrl(site.DoubanImageProxy);
    site.DanmakuApiBase = normalizeApiBaseUrl(site.DanmakuApiBase);
    site.TMDBProxy = normalizeApiBaseUrl(site.TMDBProxy);
    site.TMDBReverseProxy = normalizeApiBaseUrl(site.TMDBReverseProxy);
    site.TMDBImageBaseUrl = normalizeApiBaseUrl(
      site.TMDBImageBaseUrl || DEFAULT_TMDB_IMAGE_BASE_URL
    );
    site.BangumiApiBaseUrl = normalizeApiBaseUrl(site.BangumiApiBaseUrl);
    site.BangumiImageBaseUrl = normalizeApiBaseUrl(site.BangumiImageBaseUrl);
    site.BangumiProxy = normalizeApiBaseUrl(site.BangumiProxy);
    site.LiveChartProxy = normalizeApiBaseUrl(site.LiveChartProxy);
    site.OIDCIssuer = normalizeApiBaseUrl(site.OIDCIssuer);
  }

  if (adminConfig.AIConfig) {
    adminConfig.AIConfig.OpenAIBaseURL = normalizeApiBaseUrl(
      adminConfig.AIConfig.OpenAIBaseURL
    );
    adminConfig.AIConfig.ClaudeBaseURL = normalizeApiBaseUrl(
      adminConfig.AIConfig.ClaudeBaseURL
    );
    adminConfig.AIConfig.CustomBaseURL = normalizeApiBaseUrl(
      adminConfig.AIConfig.CustomBaseURL
    );
    adminConfig.AIConfig.DecisionOpenAIBaseURL = normalizeApiBaseUrl(
      adminConfig.AIConfig.DecisionOpenAIBaseURL
    );
    adminConfig.AIConfig.DecisionCustomBaseURL = normalizeApiBaseUrl(
      adminConfig.AIConfig.DecisionCustomBaseURL
    );
    // 新版工具式调用：补充默认值，避免旧存储配置未定义
    adminConfig.AIConfig.EnableNewMode = adminConfig.AIConfig.EnableNewMode ?? true;
    adminConfig.AIConfig.NewProtocol =
      adminConfig.AIConfig.NewProtocol ?? 'openai-completions';
    adminConfig.AIConfig.MaxContext = adminConfig.AIConfig.MaxContext ?? 131072;
    adminConfig.AIConfig.CompressThreshold = adminConfig.AIConfig.CompressThreshold ?? 90;
  }

  if (adminConfig.TelegramConfig) {
    adminConfig.TelegramConfig.apiBaseUrl = normalizeApiBaseUrl(
      adminConfig.TelegramConfig.apiBaseUrl
    );
  }

  // 同步 TMDB 图片默认地址到轻量模块，供 getTMDBImageUrl 等服务端图片拼接使用
  setServerTmdbImageBaseUrl(adminConfig.SiteConfig?.TMDBImageBaseUrl);

  // 音乐与电子书功能已移除：旧配置里的字段在下次保存配置时一并清掉
  delete (adminConfig as unknown as Record<string, unknown>).MusicConfig;
  delete (adminConfig as unknown as Record<string, unknown>).OPDSConfig;

  // 私人影库（OpenList / Emby / 小雅）与追番订阅已移除：旧配置里的字段同样清掉
  delete (adminConfig as unknown as Record<string, unknown>).OpenListConfig;
  delete (adminConfig as unknown as Record<string, unknown>).EmbyConfig;
  delete (adminConfig as unknown as Record<string, unknown>).XiaoyaConfig;
  delete (adminConfig as unknown as Record<string, unknown>)
    .AnimeSubscriptionConfig;

  return adminConfig;
}

export async function resetConfig() {
  let originConfig: AdminConfig | null = null;
  try {
    originConfig = await db.getAdminConfig();
  } catch (e) {
    console.error('获取管理员配置失败:', e);
  }
  if (!originConfig) {
    originConfig = {} as AdminConfig;
  }
  const adminConfig = await getInitConfig(
    originConfig.ConfigFile,
    originConfig.ConfigSubscribtion
  );
  cachedConfig = adminConfig;
  await db.saveAdminConfig(adminConfig);

  return;
}

export async function getCacheTime(): Promise<number> {
  const config = await getConfig();
  return config.SiteConfig.SiteInterfaceCacheTime || 7200;
}

export async function getAvailableApiSites(
  user?: string,
  specialOnly = false
): Promise<ApiSite[]> {
  const config = await getConfig();
  const specialSourceSet = new Set(config.SpecialSourceApis || []);
  // 双向隔离：普通入口只给普通源，/under 入口只给特殊源
  const filterSpecialSources = <T extends { key: string }>(sites: T[]): T[] =>
    sites.filter((site) => specialSourceSet.has(site.key) === specialOnly);
  const allApiSites = filterSpecialSources(
    config.SourceConfig.filter((s) => !s.disabled)
  );

  if (!user) {
    return allApiSites;
  }

  // localStorage 模式下直接返回所有可用源
  const storageType = process.env.NEXT_PUBLIC_STORAGE_TYPE || 'localstorage';
  if (storageType === 'localstorage') {
    return allApiSites;
  }

  // 从V2存储中获取用户信息
  const userInfoV2 = await db.getUserInfoV2(user);
  if (!userInfoV2) {
    return allApiSites;
  }

  // 优先根据用户自己的 enabledApis 配置查找
  if (userInfoV2.enabledApis && userInfoV2.enabledApis.length > 0) {
    const userApiSitesSet = new Set(userInfoV2.enabledApis);
    return allApiSites
      .filter((s) => userApiSitesSet.has(s.key))
      .map((s) => ({
        key: s.key,
        name: s.name,
        api: s.api,
        detail: s.detail,
        proxyMode: s.proxyMode,
      }));
  }

  // 如果没有 enabledApis 配置，则根据 tags 查找
  if (userInfoV2.tags && userInfoV2.tags.length > 0 && config.UserConfig.Tags) {
    const enabledApisFromTags = new Set<string>();

    // 遍历用户的所有 tags，收集对应的 enabledApis
    userInfoV2.tags.forEach((tagName) => {
      const tagConfig = config.UserConfig.Tags?.find((t) => t.name === tagName);
      if (tagConfig && tagConfig.enabledApis) {
        tagConfig.enabledApis.forEach((apiKey) =>
          enabledApisFromTags.add(apiKey)
        );
      }
    });

    if (enabledApisFromTags.size > 0) {
      return allApiSites
        .filter((s) => enabledApisFromTags.has(s.key))
        .map((s) => ({
          key: s.key,
          name: s.name,
          api: s.api,
          detail: s.detail,
          proxyMode: s.proxyMode,
        }));
    }
  }

  // 如果都没有配置，返回所有可用的 API 站点
  return allApiSites;
}

export async function setCachedConfig(config: AdminConfig) {
  cachedConfig = config;
}

export async function clearConfigCache() {
  cachedConfig = null as any;
  configInitPromise = null;
}
