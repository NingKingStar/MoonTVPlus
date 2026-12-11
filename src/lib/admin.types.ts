export interface AdminConfig {
  HomeHeroBanners?: import('./home-hero.types').HeroItem[];
  HomeHeroAutoFill?: boolean;
  HomeHeroAutoPublish?: boolean;
  ConfigSubscribtion: {
    URL: string;
    AutoUpdate: boolean;
    LastCheck: string;
    // 拉取配置代理：拉取配置订阅时使用的 HTTP 代理，留空则回退到环境变量
    // CONFIG_SUBSCRIPTION_PROXY
    Proxy?: string;
  };
  ConfigFile: string;
  SiteConfig: {
    SiteName: string;
    Announcement: string;
    // 公告显示模式：once=单次显示（每个用户每条公告仅显示一次，换公告则重新显示）；every=每次显示（每次打开首页都显示）
    AnnouncementDisplayMode?: 'once' | 'every';
    SearchDownstreamMaxPage: number;
    SiteInterfaceCacheTime: number;
    DoubanProxyType: string;
    DoubanProxy: string;
    DoubanImageProxyType: string;
    DoubanImageProxy: string;
    DisableYellowFilter: boolean;
    FluidSearch: boolean;
    // 弹幕配置
    DanmakuSourceType?: 'builtin' | 'custom';
    DanmakuApiBase: string;
    DanmakuApiToken: string;
    DanmakuAutoLoadDefault?: boolean; // 是否默认自动加载弹幕（用户可在本地覆盖）
    // TMDB配置
    TMDBApiKey?: string;
    TMDBProxy?: string;
    TMDBReverseProxy?: string;
    // TMDB 图片默认地址：用户未在本地数据源设置中配置时，图片默认使用该地址
    TMDBImageBaseUrl?: string;
    // 动漫/Bangumi配置
    BangumiDataSource?:
      | 'direct'
      | 'server-proxy'
      | 'custom-baseurl'
      | 'sakura';
    BangumiApiBaseUrl?: string;
    BangumiImageBaseUrl?: string;
    BangumiProxy?: string;
    LiveChartProxy?: string;
    BannerDataSource?: string; // 轮播图数据源：TMDB、TX 或 Douban
    RecommendationDataSource?: string; // 更多推荐数据源：Douban、TMDB、Mixed
    // 本地设置云同步模式：off=关闭，manual=手动（面板右上角备份/恢复按钮），auto=自动（进入网站静默拉取、面板打开静默同步）
    LocalSettingsSyncMode?: 'off' | 'manual' | 'auto';
    // 评论功能开关
    EnableComments: boolean;
    // 自定义去广告代码
    CustomAdFilterCode?: string;
    CustomAdFilterVersion?: number; // 代码版本号（时间戳）
    // 注册相关配置
    EnableRegistration?: boolean; // 开启注册
    RequireRegistrationInviteCode?: boolean; // 注册时要求邀请码
    RegistrationInviteCode?: string; // 通用注册邀请码
    RegistrationRequireTurnstile?: boolean; // 注册启用Cloudflare Turnstile
    LoginRequireTurnstile?: boolean; // 登录启用Cloudflare Turnstile
    TurnstileSiteKey?: string; // Cloudflare Turnstile Site Key
    TurnstileSecretKey?: string; // Cloudflare Turnstile Secret Key
    DefaultUserTags?: string[]; // 新注册用户的默认用户组
    // OIDC配置
    EnableOIDCLogin?: boolean; // 启用OIDC登录
    EnableOIDCRegistration?: boolean; // 启用OIDC注册
    OIDCIssuer?: string; // OIDC Issuer URL (用于自动发现)
    OIDCAuthorizationEndpoint?: string; // 授权端点
    OIDCTokenEndpoint?: string; // Token端点
    OIDCUserInfoEndpoint?: string; // 用户信息端点
    OIDCClientId?: string; // OIDC Client ID
    OIDCClientSecret?: string; // OIDC Client Secret
    OIDCButtonText?: string; // OIDC登录按钮文字
    OIDCMinTrustLevel?: number; // 最低信任等级（仅LinuxDo网站有效，为0时不判断）
    // 流量统计配置
    AnalyticsEnabled?: boolean; // 是否启用流量统计
    AnalyticsProvider?: 'umami' | 'google' | 'clarity' | 'custom'; // 统计服务提供商
    AnalyticsScriptUrl?: string; // 脚本URL（Umami: umami.js地址; GA: gtag URL; 自定义: 脚本src）
    AnalyticsWebsiteId?: string; // 网站ID（Umami: website_id; GA: Measurement ID如G-XXXX; 自定义: 留空）
    AnalyticsCustomScript?: string; // 自定义统计代码（仅custom模式使用，完整的HTML脚本内容）
  };
  UserConfig: {
    Users: {
      username: string;
      role: 'user' | 'admin' | 'owner';
      banned?: boolean;
      enabledApis?: string[]; // 优先级高于tags限制
      tags?: string[]; // 多 tags 取并集限制
    }[];
    Tags?: {
      name: string;
      enabledApis: string[];
      permissions?: string[];
    }[];
  };
  SpecialSourceApis?: string[]; // 特殊源 key 列表，默认对普通入口隐藏
  ClientAdSourceApis?: string[]; // 客户端去广告源 key 列表：MoonTVPlus APP / OrionTV 请求 source-detail 时 m3u8 套 proxy-m3u8
  SourceConfig: {
    key: string;
    name: string;
    api: string;
    detail?: string;
    from: 'config' | 'custom';
    disabled?: boolean;
    proxyMode?: boolean; // 代理模式开关：启用后由服务器代理m3u8和ts分片
    weight?: number; // 权重：用于排序和优选评分，默认0，范围0-100
  }[];
  CustomCategories: {
    name?: string;
    type: 'movie' | 'tv';
    query: string;
    from: 'config' | 'custom';
    disabled?: boolean;
  }[];
  LiveRefreshIntervalHours?: number; // 电视直播全局刷新间隔（小时），默认12小时
  LiveConfig?: {
    key: string;
    name: string;
    url: string; // m3u 地址
    ua?: string;
    epg?: string; // 节目单
    from: 'config' | 'custom';
    channelNumber?: number;
    disabled?: boolean;
    proxyMode?: 'full' | 'm3u8-only' | 'direct'; // 代理模式：full=全量代理，m3u8-only=仅代理m3u8，direct=直连
  }[];
  WebLiveConfig?: {
    key: string;
    name: string;
    platform: string; // 直播平台类型，如 'huya'
    roomId: string; // 房间ID
    from: 'config' | 'custom';
    disabled?: boolean;
  }[];
  WebLiveEnabled?: boolean; // 网络直播功能总开关
  ThemeConfig?: {
    enableBuiltInTheme: boolean; // 是否启用内置主题
    builtInTheme: string; // 内置主题名称
    customCSS: string; // 自定义CSS
    enableCache: boolean; // 是否启用浏览器缓存
    cacheMinutes: number; // 缓存时间（分钟）
    cacheVersion: number; // CSS版本号（用于缓存控制）
    loginBackgroundImage?: string; // 登录界面背景图
    registerBackgroundImage?: string; // 注册界面背景图
    homeBackgroundImage?: string; // 首页背景图
    // 进度条图标配置
    progressThumbType?: 'default' | 'preset' | 'custom'; // 图标类型
    progressThumbPresetId?: string; // 预制图标ID
    progressThumbCustomUrl?: string; // 自定义图标URL
    // 初始化加载样式：播放页/直播页首屏加载动画的款式
    loadingStyle?: 'classic' | 'grid' | 'talisman';
    // 评分星标样式：视频卡片右上角评分徽章的款式
    rateBadgeStyle?: 'default' | 'flag' | 'medal';
  };
  AIConfig?: {
    Enabled: boolean; // 是否启用AI问片功能
    Provider: 'openai' | 'claude' | 'custom'; // AI服务提供商
    // OpenAI配置
    OpenAIApiKey?: string;
    OpenAIBaseURL?: string; // 自定义API地址（如Azure、国内代理等）
    OpenAIModel?: string; // 模型名称，如gpt-4, gpt-3.5-turbo
    // Claude配置
    ClaudeApiKey?: string;
    ClaudeBaseURL?: string; // Claude Messages API根地址
    ClaudeModel?: string; // 模型名称，如claude-3-opus-20240229
    // 自定义配置（兼容OpenAI格式的API）
    CustomApiKey?: string;
    CustomBaseURL?: string;
    CustomModel?: string;
    // 决策模型配置
    EnableDecisionModel: boolean; // 是否启用决策模型（用AI判断是否需要联网/数据源）
    DecisionProvider?: 'openai' | 'claude' | 'custom'; // 决策模型提供商
    DecisionOpenAIApiKey?: string;
    DecisionOpenAIBaseURL?: string;
    DecisionOpenAIModel?: string;
    DecisionClaudeApiKey?: string;
    DecisionClaudeModel?: string;
    DecisionCustomApiKey?: string;
    DecisionCustomBaseURL?: string;
    DecisionCustomModel?: string;
    // 联网搜索配置
    EnableWebSearch: boolean; // 是否启用联网搜索
    WebSearchProvider?: 'tavily' | 'serper' | 'serpapi' | 'bing'; // 搜索服务提供商
    TavilyApiKey?: string; // Tavily API密钥
    SerperApiKey?: string; // Serper.dev API密钥
    SerpApiKey?: string; // SerpAPI密钥
    // 新版工具式调用配置
    EnableNewMode?: boolean; // 是否启用新版工具式调用（LLM 工具/function-calling），默认 true
    NewProtocol?: 'openai-completions' | 'openai-responses' | 'claude'; // 新版协议，默认 openai-completions
    MaxContext?: number; // 最大上下文 token 数，默认 131072（128k）
    CompressThreshold?: number; // 上下文压缩触发阈值百分比（0-100），默认 90；0=关闭
    // 功能开关
    EnableHomepageEntry: boolean; // 首页入口开关
    EnableVideoCardEntry: boolean; // VideoCard入口开关
    EnablePlayPageEntry: boolean; // 播放页入口开关
    EnableAIComments: boolean; // AI评论生成开关
    EnableAICommentsToolMode?: boolean; // AI评论走工具式调用（模型自主联网/查豆瓣/TMDB），默认关闭
    // 高级设置
    Temperature?: number; // AI温度参数（0-2），默认0.7
    MaxTokens?: number; // 最大回复token数，默认1000
    SystemPrompt?: string; // 自定义系统提示词
    EnableStreaming?: boolean; // 是否启用流式响应，默认true
    // AI问片默认消息配置
    DefaultMessageNoVideo?: string; // 无视频时的默认消息
    DefaultMessageWithVideo?: string; // 有视频时的默认消息（支持 {title} 替换符）
  };
  EmailConfig?: {
    enabled: boolean; // 是否启用邮件通知
    provider: 'smtp' | 'resend'; // 邮件发送方式
    // SMTP配置
    smtp?: {
      host: string; // SMTP服务器地址
      port: number; // SMTP端口（25/465/587）
      secure: boolean; // 是否使用SSL/TLS
      user: string; // SMTP用户名
      password: string; // SMTP密码
      from: string; // 发件人邮箱
    };
    // Resend配置
    resend?: {
      apiKey: string; // Resend API Key
      from: string; // 发件人邮箱
    };
  };
  TelegramConfig?: {
    enabled: boolean; // 是否启用 Telegram Bot
    botToken?: string; // Bot Token，仅服务端使用
    botUsername?: string; // Bot 用户名，用于前端跳转
    webhookSecret?: string; // Webhook Secret Token
    apiProxy?: string; // Telegram Bot API 系统代理（HTTP/HTTPS proxy）
    apiBaseUrl?: string; // Telegram Bot API 反代 Base URL
    loginEnabled?: boolean; // 是否启用 Telegram 登录
    bindingEnabled?: boolean; // 是否启用用户绑定
    registrationEnabled?: boolean; // 是否启用 Telegram 注册
    notificationsEnabled?: boolean; // 是否启用 Telegram 通知
    defaultNotifications?: boolean; // 新绑定用户默认开启通知
  };
}

export interface AdminConfigResult {
  Role: 'owner' | 'admin';
  Config: AdminConfig;
}
