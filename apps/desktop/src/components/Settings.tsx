import { useEffect, useState } from 'react';
import { CheckCircle2, Eye, EyeOff, Info, LoaderCircle, X } from 'lucide-react';
import { api } from '../api';
import { advisorConnectionStatus } from '../advisorConnection';
import type { AdvisorSettings, AdvisorSettingsInput } from '../types';

type Props = {
  onClose: () => void;
  onSaved: (configured: boolean) => void;
};

const defaults: AdvisorSettings = {
  base_url: 'https://api.openai.com/v1',
  model: 'gpt-4.1-mini',
  style: 'conservative',
  timeout_seconds: 60,
  redact_username_paths: true,
  configured: false,
};

export function Settings({ onClose, onSaved }: Props) {
  const [settings, setSettings] = useState(defaults);
  const [apiKey, setApiKey] = useState('');
  const [showKey, setShowKey] = useState(false);
  const [loading, setLoading] = useState(true);
  const [testing, setTesting] = useState(false);
  const [saving, setSaving] = useState(false);
  const [status, setStatus] = useState<{ tone: 'success' | 'error'; message: string } | null>(null);

  useEffect(() => {
    api.getAdvisorSettings()
      .then((value) => setSettings(value))
      .catch((error) => setStatus({ tone: 'error', message: `读取设置失败：${String(error)}` }))
      .finally(() => setLoading(false));
  }, []);

  const payload = (): AdvisorSettingsInput => ({
    base_url: settings.base_url.trim(),
    api_key: apiKey.trim() || null,
    model: settings.model.trim(),
    style: settings.style,
    timeout_seconds: settings.timeout_seconds,
    redact_username_paths: settings.redact_username_paths,
  });

  const validate = () => {
    if (!settings.base_url.trim()) return '请填写 Base URL。';
    if (!settings.model.trim()) return '请填写模型名称。';
    if (!settings.configured && !apiKey.trim()) return '首次配置需要填写 API Key。';
    if (settings.timeout_seconds < 5 || settings.timeout_seconds > 120) return '请求超时必须在 5–120 秒之间。';
    return null;
  };

  const test = async () => {
    const issue = validate();
    if (issue) { setStatus({ tone: 'error', message: issue }); return; }
    setTesting(true); setStatus(null);
    try {
      const result = await api.testAdvisor(payload());
      setStatus(advisorConnectionStatus(result));
    } catch (error) {
      setStatus({ tone: 'error', message: `连接失败：${String(error)}` });
    } finally {
      setTesting(false);
    }
  };

  const save = async () => {
    const issue = validate();
    if (issue) { setStatus({ tone: 'error', message: issue }); return; }
    setSaving(true); setStatus(null);
    try {
      const saved = await api.saveAdvisorSettings(payload());
      onSaved(saved.configured);
      onClose();
    } catch (error) {
      setStatus({ tone: 'error', message: `保存失败：${String(error)}` });
    } finally {
      setSaving(false);
    }
  };

  return (
    <div className="modal-backdrop" role="presentation" onMouseDown={(event) => { if (event.target === event.currentTarget) onClose(); }}>
      <section className="settings-modal" role="dialog" aria-modal="true" aria-labelledby="settings-title">
        <header className="modal-titlebar">
          <div><span className="modal-mark">AI</span><div><h2 id="settings-title">AI 分析设置</h2><p>OpenAI-compatible 自定义接口</p></div></div>
          <button className="icon-button subtle" onClick={onClose} aria-label="关闭设置"><X size={18} /></button>
        </header>

        <div className="settings-body" aria-busy={loading}>
          <div className="data-notice"><Info size={16} /><span>只发送目录路径、大小、文件数和扩展名分布；不会读取或上传文件内容。</span></div>
          {!loading && !settings.configured && <div className="data-notice"><Info size={16} /><span>出于安全原因，品牌升级不会读取旧版凭据；如曾配置过 AI，请重新输入 API Key。</span></div>}

          <label className="form-field">
            <span>Base URL</span>
            <input value={settings.base_url} onChange={(event) => setSettings({ ...settings, base_url: event.target.value })} placeholder="https://api.openai.com/v1" disabled={loading} />
          </label>

          <label className="form-field">
            <span>API Key <small>{settings.configured ? '已安全保存在 Windows 凭据管理器；留空表示不更换' : '首次配置必填'}</small></span>
            <div className="password-field">
              <input type={showKey ? 'text' : 'password'} value={apiKey} onChange={(event) => setApiKey(event.target.value)} placeholder={settings.configured ? '••••••••••••••••' : 'sk-…'} autoComplete="off" disabled={loading} />
              <button type="button" className="icon-button subtle" onClick={() => setShowKey((value) => !value)} aria-label={showKey ? '隐藏 API Key' : '显示 API Key'}>{showKey ? <EyeOff size={17} /> : <Eye size={17} />}</button>
            </div>
          </label>

          <label className="form-field">
            <span>模型</span>
            <input list="model-suggestions" value={settings.model} onChange={(event) => setSettings({ ...settings, model: event.target.value })} placeholder="输入模型名称" disabled={loading} />
            <datalist id="model-suggestions"><option value="gpt-4.1-mini" /><option value="deepseek-chat" /><option value="qwen-plus" /></datalist>
          </label>

          <div className="settings-row">
            <label className="form-field">
              <span>分析风格</span>
              <select value={settings.style} onChange={(event) => setSettings({ ...settings, style: event.target.value as AdvisorSettings['style'] })} disabled={loading}>
                <option value="conservative">保守</option><option value="balanced">平衡</option><option value="aggressive">激进</option>
              </select>
            </label>
            <label className="form-field">
              <span>请求超时</span>
              <div className="suffix-field"><input type="number" min={5} max={120} value={settings.timeout_seconds} onChange={(event) => setSettings({ ...settings, timeout_seconds: Number(event.target.value) })} disabled={loading} /><span>秒</span></div>
            </label>
          </div>

          <label className="privacy-toggle">
            <input type="checkbox" checked={settings.redact_username_paths} onChange={(event) => setSettings({ ...settings, redact_username_paths: event.target.checked })} disabled={loading} />
            <span><strong>隐藏用户名路径</strong><small>发送给 AI 时将当前用户根路径替换为 %USERPROFILE%</small></span>
          </label>

          {status && <div className={`form-status ${status.tone}`}>{status.tone === 'success' && <CheckCircle2 size={16} />}<span>{status.message}</span></div>}
        </div>

        <footer className="modal-actions">
          <button className="secondary-button" onClick={test} disabled={loading || testing || saving}>{testing && <LoaderCircle className="spin" size={15} />}{testing ? '测试中…' : '测试连接'}</button>
          <div className="action-spacer" />
          <button className="secondary-button" onClick={onClose}>取消</button>
          <button className="primary-button" onClick={save} disabled={loading || saving || testing}>{saving ? '保存中…' : '保存'}</button>
        </footer>
      </section>
    </div>
  );
}
