#[derive(Debug, Clone, Copy)]
pub struct Builtin {
    pub id: &'static str,
    pub name: &'static str,
    pub kind: &'static str,
    pub status: &'static str,
    pub base_url: &'static str,
    pub protocol: &'static str,
    pub login_url: &'static str,
}

pub const BUILTINS: &[Builtin] = &[
    Builtin {
        id: "zcode",
        name: "ZCode (智谱 GLM Coding)",
        kind: "ported",
        status: "ported",
        base_url: "https://open.bigmodel.cn/api/coding/paas/v4",
        protocol: "openai",
        login_url: "",
    },
    Builtin {
        id: "workbuddy",
        name: "WorkBuddy (腾讯免Key订阅池)",
        kind: "native",
        status: "native",
        base_url: "https://copilot.tencent.com/v1",
        protocol: "openai",
        login_url: "https://copilot.tencent.com/login?platform=CLI",
    },
    Builtin {
        id: "workbuddy-ai",
        name: "WorkBuddy AI (国际版)",
        kind: "native",
        status: "passthrough",
        base_url: "https://www.workbuddy.ai/v2",
        protocol: "openai",
        login_url: "https://www.workbuddy.ai/profile/keys",
    },
    Builtin {
        id: "trae-cn",
        name: "Trae CN (字节 AI IDE)",
        kind: "ported",
        status: "ported",
        base_url: "https://trae-api-cn.mchost.guru",
        protocol: "trae",
        login_url: "https://www.trae.cn",
    },
    Builtin {
        id: "doubao-work",
        name: "豆包工作 (字节办公模式)",
        kind: "ported",
        status: "ported",
        base_url: "https://www.doubao.com",
        protocol: "doubao-work",
        login_url: "https://www.doubao.com/chat/",
    },
    Builtin {
        id: "catpaw",
        name: "妙手 CatPaw (美团)",
        kind: "ported",
        status: "ported",
        base_url: "https://ai.catpaw.meituan.com",
        protocol: "catpaw",
        login_url: "https://catx.nocode.cn",
    },
    Builtin {
        id: "deepseek_web",
        name: "DeepSeek (网页模式)",
        kind: "ported",
        status: "ported",
        base_url: "https://chat.deepseek.com/api/v0",
        protocol: "deepseek-web",
        login_url: "https://chat.deepseek.com/sign_in",
    },
    Builtin {
        id: "agentmore",
        name: "AgentMore (智谱企业级)",
        kind: "ported",
        status: "placeholder",
        base_url: "https://agentmore.chatglm.cn/api/v1",
        protocol: "openai",
        login_url: "https://agentmore.chatglm.cn/",
    },
    Builtin {
        id: "wenxin_web",
        name: "文心一言 (百度免Key账号池)",
        kind: "ported",
        status: "placeholder",
        base_url: "https://chat.baidu.com/aichat/api/conversation",
        protocol: "openai",
        login_url: "https://wappass.baidu.com/passport/?login&u=https%3A%2F%2Fwenxin.baidu.com%2F",
    },
    Builtin {
        id: "meoo",
        name: "Meoo (阿里云秒悟)",
        kind: "ported",
        status: "placeholder",
        base_url: "https://meoo.com/api/v1",
        protocol: "openai",
        login_url: "https://meoo.com",
    },
    Builtin {
        id: "raccoon",
        name: "小浣熊 (商汤通用模型池)",
        kind: "native",
        status: "native",
        base_url: "https://xiaohuanxiong.com/api/web/llm/v2",
        protocol: "openai",
        login_url: "https://xiaohuanxiong.com",
    },
    Builtin {
        id: "runable",
        name: "Runable (多模型聚合池)",
        kind: "ported",
        status: "placeholder",
        base_url: "https://api.runable.com/v1",
        protocol: "openai",
        login_url: "https://runable.com",
    },
    Builtin {
        id: "dangbei",
        name: "当贝 AI (DeepSeek 专线)",
        kind: "ported",
        status: "placeholder",
        base_url: "https://ai.dangbei.com/api/v1",
        protocol: "openai",
        login_url: "https://ai.dangbei.com/chat",
    },
    Builtin {
        id: "loomy",
        name: "Loomy (讯飞)",
        kind: "native",
        status: "passthrough",
        base_url: "https://loomyad.xunfei.cn/api/v1",
        protocol: "openai",
        login_url: "https://loomyad.xunfei.cn",
    },
    Builtin {
        id: "tabbit",
        name: "Tabbit (极速免费模型池)",
        kind: "ported",
        status: "placeholder",
        base_url: "https://api.tabbit.ai/v1",
        protocol: "openai",
        login_url: "https://tabbit.ai",
    },
    Builtin {
        id: "deepseek",
        name: "DeepSeek (深度求索)",
        kind: "passthrough",
        status: "passthrough",
        base_url: "https://api.deepseek.com/v1",
        protocol: "openai",
        login_url: "",
    },
    Builtin {
        id: "siliconflow",
        name: "SiliconFlow (硅基流动)",
        kind: "passthrough",
        status: "passthrough",
        base_url: "https://api.siliconflow.cn/v1",
        protocol: "openai",
        login_url: "",
    },
    Builtin {
        id: "openai",
        name: "OpenAI",
        kind: "passthrough",
        status: "passthrough",
        base_url: "https://api.openai.com/v1",
        protocol: "openai",
        login_url: "",
    },
    Builtin {
        id: "anthropic",
        name: "Anthropic Claude",
        kind: "passthrough",
        status: "passthrough",
        base_url: "https://api.anthropic.com/v1",
        protocol: "anthropic",
        login_url: "",
    },
    Builtin {
        id: "openrouter",
        name: "OpenRouter",
        kind: "passthrough",
        status: "passthrough",
        base_url: "https://openrouter.ai/api/v1",
        protocol: "openai",
        login_url: "",
    },
    Builtin {
        id: "tencent",
        name: "Tencent Hunyuan (腾讯混元)",
        kind: "passthrough",
        status: "passthrough",
        base_url: "https://api.hunyuan.cloud.tencent.com/v1",
        protocol: "openai",
        login_url: "",
    },
    Builtin {
        id: "qoder_cn",
        name: "Qoder CN (通义千问编程)",
        kind: "ported",
        status: "ported",
        base_url: "",
        protocol: "qoder",
        login_url: "",
    },
    Builtin {
        id: "cline",
        name: "Cline (cline.bot)",
        kind: "ported",
        status: "ported",
        base_url: "https://api.cline.bot/api/v1",
        protocol: "cline",
        login_url: "https://app.cline.bot",
    },
    Builtin {
        id: "codex",
        name: "Codex (ChatGPT 订阅)",
        kind: "ported",
        status: "ported",
        base_url: "https://chatgpt.com/backend-api/codex",
        protocol: "codex",
        login_url: "https://chatgpt.com/codex",
    },
    Builtin {
        id: "antigravity",
        name: "Antigravity (Google 账号)",
        kind: "ported",
        status: "ported",
        base_url: "https://daily-cloudcode-pa.googleapis.com",
        protocol: "antigravity",
        login_url: "https://antigravity.google",
    },
    Builtin {
        id: "github-copilot",
        name: "GitHub Copilot",
        kind: "ported",
        status: "ported",
        base_url: "https://api.githubcopilot.com",
        protocol: "copilot",
        login_url: "https://github.com/login/device",
    },
    Builtin {
        id: "minimax-code",
        name: "MiniMax Code",
        kind: "ported",
        status: "ported",
        base_url: "https://agent.minimax.cn/mavis/api/v1/llm/v1",
        protocol: "minimax",
        login_url: "https://agent.minimax.cn",
    },
];

pub fn find(id: &str) -> Option<&'static Builtin> {
    BUILTINS.iter().find(|b| b.id == id)
}

pub fn default_config(b: &Builtin) -> rx_core::config::ProviderConfig {
    rx_core::config::ProviderConfig {
        id: b.id.into(),
        name: b.name.into(),
        kind: b.kind.into(),
        status: b.status.into(),
        enabled: true,
        base_url: b.base_url.into(),
        protocol: b.protocol.into(),
        auth_mode: "bearer".into(),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_27_present() {
        assert_eq!(BUILTINS.len(), 27);
        let mut ids: Vec<&str> = BUILTINS.iter().map(|b| b.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), 27);
    }

    #[test]
    fn placeholder_ids_present() {
        for id in [
            "agentmore",
            "wenxin_web",
            "meoo",
            "runable",
            "dangbei",
            "tabbit",
        ] {
            let b = find(id).expect(id);
            assert_eq!(b.status, "placeholder");
        }
    }
}
