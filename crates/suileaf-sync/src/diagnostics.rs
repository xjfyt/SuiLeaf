//! 故障分类由调用点和传输状态决定。UI 无需显示服务端响应、路径或配置值。

use std::fmt;

#[derive(Debug, Copy, Clone)]
pub(super) enum Issue {
    Read,
    Authenticate,
    Download,
    Probe,
    Upload,
    Publish,
    Confirm,
    Concurrent,
    Missing,
    Timeout,
    Access,
    Cancel,
    Capacity,
}

impl Issue {
    fn message(self) -> &'static str {
        match self {
            Self::Read => "无法读取云端版本。已保留本机内容，请检查网络和同步位置。",
            Self::Authenticate => "无法验证云端数据。请核对当前笔记库和同步目录。",
            Self::Download => "下载或校验未完成，本次远端修改未应用。请检查存储空间和云端历史。",
            Self::Probe => "条件写入检查未通过。已暂停发布，请确认存储支持阻止过期写入。",
            Self::Upload => "未完成加密数据上传。已保留本机修改，可稍后重试。",
            Self::Publish => "发布云端版本时连接中断。请重试以核实写入结果。",
            Self::Confirm => "云端写入未能核对。已保留待传记录，请重试。",
            Self::Concurrent => "本机或云端在同步期间连续变化。已保留双方版本，请稍后重试。",
            Self::Missing => "找不到先前同步的云端入口。已停止发布，请先核对目录和备份。",
            Self::Timeout => "访问对象存储超时。已保留本机记录，请稍后重试。",
            Self::Access => "对象存储拒绝访问。请检查凭据、授权范围、区域和系统时间。",
            Self::Cancel => "同步已取消。下次同步会重新核对云端状态。",
            Self::Capacity => "云端完整历史将超出恢复上限。已保留待传记录，请先备份本机数据。",
        }
    }
}

impl fmt::Display for Issue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for Issue {}

/// 面向用户的静态故障说明。传输错误优先，之后按同步阶段提示。
/// 所有未知错误都使用固定文案，不回传任何外部输入。
pub fn failure_message(error: &anyhow::Error) -> &'static str {
    error
        .root_cause()
        .downcast_ref::<Issue>()
        .or_else(|| error.downcast_ref::<Issue>())
        .map_or(
            "同步未完成。请检查本机存储和同步设置，确认后重试。",
            |issue| issue.message(),
        )
}
