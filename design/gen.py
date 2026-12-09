# Generates index.html (nosnya screen mockups)
I = {
 'chat':'<path d="M21 12a8 8 0 0 1-11.6 7.1L4 20l1-4.6A8 8 0 1 1 21 12z"/>',
 'home':'<path d="M3 10.5 12 3l9 7.5V20a1 1 0 0 1-1 1h-5v-6H9v6H4a1 1 0 0 1-1-1z"/>',
 'bell':'<path d="M6 8a6 6 0 1 1 12 0c0 7 3 8 3 8H3s3-1 3-8"/><path d="M10 20a2 2 0 0 0 4 0"/>',
 'user':'<circle cx="12" cy="8" r="4"/><path d="M4 21a8 8 0 0 1 16 0"/>',
 'plus':'<path d="M12 5v14M5 12h14"/>',
 'search':'<circle cx="11" cy="11" r="7"/><path d="m20 20-4-4"/>',
 'back':'<path d="m15 5-7 7 7 7"/>',
 'info':'<circle cx="12" cy="12" r="9"/><path d="M12 11v5M12 8h.01"/>',
 'send':'<path d="M12 19V5M5 12l7-7 7 7"/>',
 'reply':'<path d="M9 14 4 9l5-5"/><path d="M4 9h11a5 5 0 0 1 5 5v6"/>',
 'rp':'<path d="m17 2 4 4-4 4"/><path d="M3 11V9a3 3 0 0 1 3-3h15M7 22l-4-4 4-4"/><path d="M21 13v2a3 3 0 0 1-3 3H3"/>',
 'heart':'<path d="M19 14c1.5-1.5 3-3.2 3-5.5A5.5 5.5 0 0 0 12 5 5.5 5.5 0 0 0 2 8.5c0 2.3 1.5 4 3 5.5l7 7z"/>',
 'zap':'<path d="M13 2 4 14h7l-1 8 9-12h-7z"/>',
 'gear':'<circle cx="12" cy="12" r="3"/><path d="M19.4 15a1.7 1.7 0 0 0 .3 1.8l.1.1a2 2 0 1 1-2.8 2.8l-.1-.1a1.7 1.7 0 0 0-1.8-.3 1.7 1.7 0 0 0-1 1.5V21a2 2 0 1 1-4 0v-.1a1.7 1.7 0 0 0-1.1-1.5 1.7 1.7 0 0 0-1.8.3l-.1.1a2 2 0 1 1-2.8-2.8l.1-.1a1.7 1.7 0 0 0 .3-1.8 1.7 1.7 0 0 0-1.5-1H3a2 2 0 1 1 0-4h.1a1.7 1.7 0 0 0 1.5-1.1 1.7 1.7 0 0 0-.3-1.8l-.1-.1a2 2 0 1 1 2.8-2.8l.1.1a1.7 1.7 0 0 0 1.8.3H9a1.7 1.7 0 0 0 1-1.5V3a2 2 0 1 1 4 0v.1a1.7 1.7 0 0 0 1 1.5 1.7 1.7 0 0 0 1.8-.3l.1-.1a2 2 0 1 1 2.8 2.8l-.1.1a1.7 1.7 0 0 0-.3 1.8V9a1.7 1.7 0 0 0 1.5 1H21a2 2 0 1 1 0 4h-.1a1.7 1.7 0 0 0-1.5 1z"/>',
 'smile':'<circle cx="12" cy="12" r="9"/><path d="M8 14s1.5 2 4 2 4-2 4-2M9 9h.01M15 9h.01"/>',
 'img':'<rect x="3" y="3" width="18" height="18" rx="3"/><circle cx="9" cy="9" r="2"/><path d="m21 15-5-5L5 21"/>',
 'pin':'<path d="M12 17v5M9 3h6l-1 7 4 4H6l4-4z"/>',
 'more':'<circle cx="5" cy="12" r="1"/><circle cx="12" cy="12" r="1"/><circle cx="19" cy="12" r="1"/>',
 'key':'<circle cx="7.5" cy="15.5" r="4.5"/><path d="m10.7 12.3 9.3-9.3M16 7l3 3M14 9l2 2"/>',
 'eye':'<path d="M2 12s3.5-7 10-7 10 7 10 7-3.5 7-10 7S2 12 2 12z"/><circle cx="12" cy="12" r="3"/>',
}
def ic(n,cls=''): return f'<svg viewBox="0 0 24 24" class="{cls}">{I[n]}</svg>'
def status(): return '<div class="status"><span>9:41</span><div class="isl"></div><div class="ic"><span style="font-size:13px">●●●●</span><div class="bat"></div></div></div>'
def tabbar(on):
    t=[('chat','チャット',3),('home','タイムライン',0),('bell','通知',5),('user','自分',0)]
    h=''
    for i,(k,l,b) in enumerate(t):
        bd=f'<span class="bd">{b}</span>' if b else ''
        h+=f'<div class="tab {"on" if i==on else ""}">{ic(k)}{l}{bd}</div>'
    return f'<div class="tabbar">{h}</div><div class="home"></div>'
def av(c,t,s=30): return f'<div class="av" style="width:{s}px;height:{s}px;background:{c};font-size:{s*0.42:.0f}px">{t}</div>'
def phone(inner,cap,desc,light=False):
    return f'<div><div class="phone {"light" if light else ""}">{status()}{inner}</div><div class="cap">{cap}<span>{desc}</span></div></div>'

# 1 Channel list
chans=[('#8B7CFF22','🦀','nostr-dev','jack: NIP-29 との違い、まとめたよ','21:07:42',12,True),
('#3DD68C22','🍵','雑談','ゆき: 今日は寒いね〜','21:04:10',3,True),
('#FFB64822','⚡','zap-lounge','ken: 21 sats ありがとう！','20:51:33',0,False),
('#FF6B6B22','🎮','ゲーム部','あお: 今夜やる人〜？','20:12:05',0,False),
('#4FA3FF22','📷','写真','画像','18:30:21',0,False),
('#B3A9FF22','🌙','夜更かし','みなみ: おやすみ','12/07 23:41:08',0,False)]
L=''
for i,(bg,e,n,p,t,u,live) in enumerate(chans):
    if i==0: L+='<div class="sec">参加中</div>'
    if i==4: L+='<div class="sec">ミュート中</div>'
    ub=f'<span class="unread">{u}</span>' if u else ''
    lv='<span class="live"></span>' if live else ''
    op='style="opacity:.55"' if i>=4 else ''
    L+=f'<div class="chan" {op}><div class="ci" style="background:{bg}">{e}</div><div class="m"><div class="n"><span>{n}</span><small>{t}</small></div><div class="meta"><div class="p">{lv}{p}</div>{ub}</div></div></div>'
s1=f'''<div class="nav"><div class="t">チャット</div><div class="ibtn">{ic("search")}</div><div class="ibtn" style="background:var(--ac);color:#fff">{ic("plus")}</div></div>
<div class="chips"><div class="chip on">参加中</div><div class="chip">見つける</div><div class="chip">フォロー中の人がいる</div></div>
<div class="body">{L}</div>{tabbar(0)}'''

# 2 Channel chat
def m(c,t,name,col,text,tm,cont=False,reacts=''):
    a='<div style="width:30px"></div>' if cont else av(c,t)
    who='' if cont else f'<div class="who" style="color:{col}">{name}<span class="tm">{tm}</span></div>'
    return f'<div class="msg">{a}<div class="bub">{who}{text}</div></div>{reacts}'
s2=f'''<div class="nav" style="gap:10px;padding-bottom:8px;border-bottom:.5px solid var(--line)"><div style="color:var(--ac)">{ic("back","ico")}</div>
<div style="width:36px;height:36px;border-radius:11px;background:#8B7CFF22;display:grid;place-items:center;font-size:18px">🦀</div>
<div style="flex:1"><div style="font-weight:700;font-size:16px">nostr-dev</div><div style="font-size:12px;color:var(--tx3)"><span class="live"></span>128人 · relay 4</div></div>
<div class="ibtn">{ic("pin")}</div><div class="ibtn">{ic("info")}</div></div>
<div class="body"><div class="msgs">
<div class="day">今日</div>
{m("#E0794B","J","jack","#FF9C6E","NIP-28 と NIP-29 の違い、まとめたよ。28 はリレーに依存しないのが良いところ","21:02:15")}
{m("#E0794B","J","","","",'',True).replace('<div class="bub"></div>','')[:0]}
<div class="msg"><div style="width:30px"></div><div class="bub">モデレーションは kind 43/44 でクライアント側</div></div>
<div class="reacts"><span class="rc on">🔥 5</span><span class="rc">👍 2</span><span class="rc"><span class="emoji"></span> 3</span></div>
{m("#2E9E7A","ゆ","ゆき","#3DD68C",'<div class="reply">jack: モデレーションは kind 43/44…</div>なるほど、じゃあ非表示はローカルで持つ感じか <span class="emoji"></span>',"21:04:10")}
<div class="msg mine"><div class="bub"><span class="ment">@jack</span> nosnya でもミュートはローカル＋NIP-51 で同期する予定です</div></div>
<div class="reacts" style="justify-content:flex-end"><span class="rc">👀 1</span></div>
{m("#4F6BD8","K","ken","#7FA2FF",'スクショ<div class="img"></div>',"21:07:42")}
</div>
<div style="position:absolute;right:14px;bottom:12px;background:var(--bg3);border-radius:16px;padding:6px 12px;font-size:13px;font-weight:600;box-shadow:0 4px 12px rgba(0,0,0,.3)">↓ 新着 3</div></div>
<div style="flex:none;padding:6px 14px 0;display:flex;gap:6px;align-items:center;font-size:12px;color:var(--tx2)"><span style="display:inline-flex;gap:5px;align-items:center;padding:3px 9px;border-radius:10px;background:var(--acbg);color:var(--ac2);font-weight:700;white-space:nowrap">◎ jp-cluster</span><span>空いている 3 台に送信（r・x・n）</span></div><div class="composer"><div class="ibtn">{ic("plus")}</div><div class="in">nostr-dev へメッセージ</div><div class="ibtn">{ic("smile")}</div><div class="send">{ic("send","ico")}</div></div><div class="home"></div>'''

# 3 Channel info
s3=f'''<div class="nav"><div style="color:var(--ac)">{ic("back","ico")}</div><div class="t small" style="flex:1">チャンネル情報</div><div style="width:20px"></div></div>
<div class="body"><div style="text-align:center;padding:10px 0 18px">
<div style="width:88px;height:88px;border-radius:26px;background:#8B7CFF22;display:grid;place-items:center;font-size:44px;margin:0 auto">🦀</div>
<div style="font-size:22px;font-weight:800;margin-top:12px">nostr-dev</div>
<div style="color:var(--tx2);font-size:14px;margin:6px 32px;line-height:1.5">Nostr クライアントやリレーを作っている人の雑談チャンネル。NIP の相談もどうぞ</div>
<div style="display:flex;gap:10px;justify-content:center;margin-top:14px"><span class="btn ac">参加中 ✓</span><span class="btn ghost">共有</span><span class="btn ghost">🔕</span></div></div>
<div class="sec">作成者</div><div class="group"><div class="cell">{av("#E0794B","J",32)}<div style="flex:1"><b>jack</b><div style="font-size:12px;color:var(--tx3)">npub1sg6p…h8x2</div></div></div></div>
<div class="sec">リレー</div><div class="group">
<div class="cell"><div class="dot"></div><div style="flex:1">wss://relay.damus.io</div><span class="tag">32ms</span></div>
<div class="cell"><div class="dot"></div><div style="flex:1">wss://yabu.me</div><span class="tag">18ms</span></div>
<div class="cell"><div class="dot" style="background:var(--zap)"></div><div style="flex:1">wss://nos.lol</div><span class="tag">再接続中</span></div></div>
<div class="sec">ID</div><div class="group"><div class="cell" style="font-family:ui-monospace,monospace;font-size:12px;color:var(--tx2)">nevent1qqs8v…k3zq <span style="margin-left:auto;color:var(--ac);font-family:-apple-system">コピー</span></div></div>
</div>'''

# 4 Timeline
def post(c,t,n,h,tm,tx,r,rp,l,z):
    return f'''<div class="post">{av(c,t,42)}<div style="flex:1"><div class="h"><b>{n}</b><span class="g">{h} · {tm}</span></div><div class="tx">{tx}</div>
<div class="acts"><span>{ic("reply")}{r}</span><span>{ic("rp")}{rp}</span><span>{ic("heart")}{l}</span><span style="color:var(--zap)">{ic("zap")}{z}</span></div></div></div>'''
s4=f'''<div class="nav"><div class="t">タイムライン</div><div class="ibtn">{ic("search")}</div></div>
<div class="chips"><div class="chip on">フォロー</div><div class="chip">グローバル</div><div class="chip">リスト: 開発者</div></div>
<div class="body" style="display:flex;flex-direction:column;justify-content:flex-end">
{post("#C2458B","み","みなみ","@minami","20:29:03","新しいリレー立てました。日本向け、無料です",8,12,66,"500")}
{post("#4F6BD8","K","ken","@ken.btc","20:57:40","<span class='ment'>#nostr</span> のチャンネル、思ったより盛り上がってる。<span class='ment'>nostr-dev</span> おすすめ<div class='img' style='width:290px;height:120px'></div>",5,3,41,"2.1k")}
{post("#2E9E7A","ゆ","ゆき","@yuki","21:06:12","朝ごはんにおにぎり作った <span class='emoji'></span>",2,0,14,"210")}
</div>
<div style="flex:none;padding:6px 14px 0;display:flex;gap:6px;align-items:center;font-size:12px;color:var(--tx2)"><span style="display:inline-flex;gap:5px;align-items:center;padding:3px 9px;border-radius:10px;background:var(--acbg);color:var(--ac2);font-weight:700;white-space:nowrap">◎ jp-cluster</span><span>空いている 3 台に送信（r・x・n）</span></div><div class="composer" style="padding-bottom:8px"><div class="ibtn">{ic("plus")}</div><div class="in">いまどうしてる？</div><div class="ibtn">{ic("smile")}</div><div class="send">{ic("send","ico")}</div></div>
{tabbar(1)}'''

# 5 Notifications
def nt(k,c,t,txt,sub,tm):
    return f'<div class="noti"><div class="k">{k}</div><div style="flex:1"><div style="display:flex;gap:4px">{av(c,t,28)}</div><div style="margin-top:6px;line-height:1.45">{txt} <span style="color:var(--tx3);font-size:13px">{tm}</span></div><div style="color:var(--tx2);font-size:14px;margin-top:2px">{sub}</div></div></div>'
s5=f'''<div class="nav"><div class="t">通知</div><div class="ibtn">{ic("gear")}</div></div>
<div class="chips"><div class="chip on">すべて</div><div class="chip">メンション</div><div class="chip">チャンネル</div><div class="chip">⚡ Zap</div></div>
<div class="body">
{nt("💬","#E0794B","J","<b>jack</b> が <b>#nostr-dev</b> であなたに返信","nosnya いいね、TestFlight 待ってる","21:07:42")}
{nt("⚡","#4F6BD8","K","<b>ken</b> が 210 sats を Zap","スクショ助かりました","21:01:19")}
{nt("🔥","#2E9E7A","ゆ","<b>ゆき</b> と他 4人がリアクション","nosnya でもミュートはローカル＋NIP-51…","20:54:57")}
{nt("🔁","#C2458B","み","<b>みなみ</b> がリポスト","Rust と Swift の FFI、UniFFI が楽","20:10:44")}
{nt("👋","#8B7CFF","あ","<b>あお</b> があなたをフォロー","","18:22:30")}
</div>{tabbar(2)}'''

# 6 Profile
s6=f'''<div class="cover" style="margin-top:-54px;height:170px"></div>
<div style="padding:0 16px;margin-top:-44px;display:flex;align-items:flex-end;justify-content:space-between">
<div style="border:4px solid var(--bg);border-radius:50%">{av("#6F5FF0","こ",84)}</div><div style="display:flex;gap:8px"><span class="ibtn">{ic("zap")}</span><span class="btn ghost">編集</span></div></div>
<div style="padding:10px 16px 0"><div style="font-size:22px;font-weight:800">kojira</div>
<div style="color:var(--tx3);font-size:14px">kojira@example.com ✓ · npub1k0j…9ra</div>
<div style="margin-top:8px;line-height:1.5">nosnya を作っています 🦀 Swift + Rust</div>
<div style="margin-top:8px;font-size:14px;color:var(--tx2)"><b style="color:var(--tx)">312</b> フォロー　<b style="color:var(--tx)">1,204</b> フォロワー　<b style="color:var(--tx)">9</b> チャンネル</div></div>
<div class="seg"><div class="on">投稿</div><div>チャンネル</div><div>リアクション</div></div>
<div class="body">{post("#6F5FF0","こ","kojira","@kojira","12/07 20:15:33","nosnya の画面デザイン作り中。パブリックチャット中心にします",6,4,52,"1k")}</div>{tabbar(3)}'''

# 7 Onboarding
s7=f'''<div class="body" style="display:flex;flex-direction:column;align-items:center;padding:0 28px">
<div style="margin-top:110px;width:96px;height:96px;border-radius:28px;background:linear-gradient(135deg,#8B7CFF,#3DD6C4);display:grid;place-items:center;font-size:50px;font-weight:900;color:#fff;letter-spacing:-2px">n</div>
<div style="font-size:36px;font-weight:900;margin-top:20px;letter-spacing:-1px">nosnya</div>
<div style="color:var(--tx2);text-align:center;margin-top:10px;line-height:1.6">軽くて速い、Nostr のパブリックチャット</div>
<div style="flex:1"></div>
<div style="width:100%;display:flex;flex-direction:column;gap:12px;margin-bottom:24px">
<div class="btn ac" style="text-align:center;padding:15px;border-radius:14px;font-size:16px">はじめる（鍵を作る）</div>
<div class="btn ghost" style="text-align:center;padding:15px;border-radius:14px;font-size:16px;display:flex;gap:8px;justify-content:center">{ic("key","ico")} nsec でログイン</div>
<div class="btn ghost" style="text-align:center;padding:15px;border-radius:14px;font-size:16px;display:flex;gap:8px;justify-content:center;border:none;color:var(--tx2)">{ic("eye","ico")} npub で見るだけ</div>
</div><div style="font-size:12px;color:var(--tx3);margin-bottom:40px;text-align:center">秘密鍵はこの端末の Keychain にだけ保存されます</div></div>'''

# 8 Settings / relays
s8=f'''<div class="nav"><div style="color:var(--ac)">{ic("back","ico")}</div><div class="t small" style="flex:1">リレー</div><div style="color:var(--ac);font-weight:600">追加</div></div>
<div class="body"><div class="sec">読み書き（NIP-65）</div><div class="group">
<div class="cell"><div class="dot"></div><div style="flex:1">wss://yabu.me</div><span class="tag">読</span><span class="tag">書</span></div>
<div class="cell"><div class="dot"></div><div style="flex:1">wss://relay.damus.io</div><span class="tag">読</span><span class="tag">書</span></div>
<div class="cell"><div class="dot" style="background:var(--zap)"></div><div style="flex:1">wss://nos.lol</div><span class="tag">読</span></div></div>
<div class="sec">接続</div><div class="group">
<div class="cell"><div style="flex:1">同時に接続するリレーの上限</div><span style="color:var(--tx2)">8</span></div>
<div class="cell"><div style="flex:1">outbox で相手のリレーを使う</div><div style="width:50px;height:30px;border-radius:15px;background:var(--ok);position:relative"><div style="position:absolute;right:2px;top:2px;width:26px;height:26px;border-radius:13px;background:#fff"></div></div></div></div>
<div class="sec">端末の保存（nostrdb）</div><div class="group">
<div class="cell"><div style="flex:1">イベント</div><span style="color:var(--tx2)">48,210 件</span></div>
<div class="cell"><div style="flex:1">DB の大きさ</div><span style="color:var(--tx2)">62 MB / 512 MB</span></div>
<div class="cell"><div style="flex:1">画像キャッシュ</div><span style="color:var(--tx2)">118 MB</span></div>
<div class="cell" style="color:var(--red)">キャッシュを消す</div></div></div>'''


s9=f'''<div class="nav"><div style="color:var(--ac)">{ic("back","ico")}</div><div class="t small" style="flex:1">表示</div><div style="width:20px"></div></div>
<div class="body"><div class="sec">文字サイズ</div><div class="group">
<div class="cell" style="flex-direction:column;align-items:stretch;gap:12px">
<div style="display:flex;justify-content:space-between;align-items:flex-end"><span style="font-size:12px">あ</span><span style="font-size:14px">あ</span><span style="font-size:16px;color:var(--ac);font-weight:800">あ</span><span style="font-size:19px">あ</span><span style="font-size:23px">あ</span></div>
<div style="height:4px;border-radius:2px;background:var(--bg3);position:relative"><div style="width:50%;height:4px;border-radius:2px;background:var(--ac)"></div><div style="position:absolute;left:50%;top:-10px;transform:translateX(-50%);width:24px;height:24px;border-radius:12px;background:#fff;box-shadow:0 2px 6px rgba(0,0,0,.4)"></div></div>
<div style="display:flex;justify-content:space-between;font-size:12px;color:var(--tx3)"><span>小</span><span>やや小</span><span style="color:var(--ac2)">標準</span><span>大</span><span>特大</span></div></div>
<div class="cell"><div style="flex:1">iOS の文字サイズに合わせる</div><div style="width:50px;height:30px;border-radius:15px;background:var(--bg3);position:relative"><div style="position:absolute;left:2px;top:2px;width:26px;height:26px;border-radius:13px;background:#fff"></div></div></div></div>
<div class="sec">プレビュー</div><div class="group"><div class="cell" style="display:block">
<div class="msg" style="margin:0">{av("#E0794B","J")}<div class="bub" style="background:var(--bg3)"><div class="who" style="color:#FF9C6E">jack<span class="tm">21:02:15</span></div>文字の大きさはここで確かめられます</div></div></div></div>
<div class="sec">投稿のしかた</div><div class="group">
<div class="cell"><div style="flex:1">下の入力欄から（チャット式）</div><span style="color:var(--ac);font-weight:700">✓</span></div>
<div class="cell"><div style="flex:1">＋ボタンで投稿画面を開く</div></div></div>
<div class="sec">時刻の表示</div><div class="group">
<div class="cell"><div style="flex:1">絶対時刻（21:02:15）</div><span style="color:var(--ac);font-weight:700">✓</span></div>
<div class="cell"><div style="flex:1">相対時刻（3分前）</div></div>
<div class="cell"><div style="flex:1">秒まで表示</div><div style="width:50px;height:30px;border-radius:15px;background:var(--ok);position:relative"><div style="position:absolute;right:2px;top:2px;width:26px;height:26px;border-radius:13px;background:#fff"></div></div></div>
<div class="cell"><div style="flex:1">24時間表記</div><div style="width:50px;height:30px;border-radius:15px;background:var(--ok);position:relative"><div style="position:absolute;right:2px;top:2px;width:26px;height:26px;border-radius:13px;background:#fff"></div></div></div></div>
<div style="font-size:12px;color:var(--tx3);padding:0 20px">今日の発言は時刻だけ、それより前は日付も付けます（12/07 23:41:08）。</div>
<div class="sec">テーマ</div><div class="group"><div class="cell"><div style="flex:1">外観</div><span style="color:var(--tx2)">端末に合わせる ›</span></div></div></div>'''

def mem(url,load,st,col,note=''):
    bar=f'<div style="width:44px;height:5px;border-radius:3px;background:var(--bg3);overflow:hidden"><div style="width:{load}%;height:5px;background:{col}"></div></div>'
    return f'<div class="cell"><div class="dot" style="background:{col}"></div><div style="flex:1;min-width:0"><div>{url}</div><div style="font-size:12px;color:var(--tx3)">{note}</div></div>{bar}<span class="tag" style="min-width:52px;text-align:center">{st}</span></div>'
s10=f'''<div class="nav"><div style="color:var(--ac)">{ic("back","ico")}</div><div class="t small" style="flex:1">クラスタ</div><div style="color:var(--ac);font-weight:600">追加</div></div>
<div class="body">
<div class="group" style="margin-top:6px"><div class="cell" style="display:block;line-height:1.5">
<div style="display:flex;align-items:center;gap:8px"><span style="font-size:18px;font-weight:800">jp-cluster</span><span class="tag" style="background:var(--acbg);color:var(--ac2)">参加中</span></div>
<div style="font-size:13px;color:var(--tx2);margin-top:4px">互いに了解したリレー 3 台が、印の付いた投稿を取り込み合っています。その中で空いている 3 台につなぐだけで、クラスタ全体を読み書きできます。</div></div></div>
<div class="sec">メンバー（空いている順・上から 3 台につなぐ）</div><div class="group">
{mem("r.kojira.io","15","接続中","var(--ok)","load 15 · 起点 · ✓ self 署名")}
{mem("x.kojira.io","25","接続中","var(--ok)","load 25 · ✓ self 署名")}
{mem("n.kojira.io","40","接続中","var(--ok)","load 40 · ✓ self 署名")}
{mem("relay.example.jp","60","待機","var(--tx3)","load 60 · 4 番目に空いている")}
</div>
<div class="sec">使わないリレー</div><div class="group">
{mem("busy.example.jp","85","控える","var(--zap)","load 85 · 混雑")}
</div>
<div class="sec">設定</div><div class="group">
<div class="cell"><div style="flex:1">クラスタを使う</div><div style="width:50px;height:30px;border-radius:15px;background:var(--ok);position:relative"><div style="position:absolute;right:2px;top:2px;width:26px;height:26px;border-radius:13px;background:#fff"></div></div></div>
<div class="cell"><div style="flex:1">つなぐ台数</div><span style="color:var(--tx2)">3 ›</span></div>
<div class="cell"><div style="flex:1">投稿に C タグを付けて広げる</div><div style="width:50px;height:30px;border-radius:15px;background:var(--ok);position:relative"><div style="position:absolute;right:2px;top:2px;width:26px;height:26px;border-radius:13px;background:#fff"></div></div></div>
<div class="cell"><div style="flex:1">プロフィールとリレーリストも広げる</div><div style="width:50px;height:30px;border-radius:15px;background:var(--ok);position:relative"><div style="position:absolute;right:2px;top:2px;width:26px;height:26px;border-radius:13px;background:#fff"></div></div></div>
<div class="cell"><div style="flex:1">起点のリレー</div><span style="color:var(--tx2)">r.kojira.io ›</span></div></div>
<div style="font-size:12px;color:var(--tx3);padding:0 20px;line-height:1.5">申告が取れないときは NIP-65 のリレーを使う。DM は広げない。</div>
</div>'''

screens=[(s1,'1. チャット一覧（起動時の画面）','参加中のチャンネルを最後の発言順に並べる。緑の点は直近に発言があったチャンネル。「見つける」でフォロー中の人がいるチャンネルを探せる。'),
(s2,'2. チャンネル','入力欄の上に、jp-cluster に広げるかどうかと送り先を表示（タップで切り替え）。チャット中心の主画面。連続した発言はまとめて表示。返信の引用、リアクション（カスタム絵文字も可）、画像を扱う。下に新着ボタン。'),
(s3,'3. チャンネル情報','kind 40/41 のメタデータ、作成者、使っているリレーとその状態、共有用の nevent。'),
(s4,'4. タイムライン','kind 1 のフォロー／グローバル／リスト。Discord のように新しい投稿が下に来て、下の入力欄からそのまま投稿する（既定）。＋ボタン式は設定で選べる。'),
(s5,'5. 通知','メンション・チャンネルでの返信・リアクション・Zap・フォローを種類ごとに絞り込める。'),
(s6,'6. 自分（プロフィール）','kind 0、NIP-05、フォロー数、参加しているチャンネル。'),
(s7,'7. はじめの画面','鍵を作る／nsec で入る／npub で見るだけ。'),
(s8,'8. リレーと保存','NIP-65 のリレー、接続数の上限、nostrdb の使用量とキャッシュ。'),
(s10,'10. クラスタ（relay-discovery）','kind 30166 の自己申告を #C で集め、NIP-11 の self で署名を確かめ、相互 peer のリレーだけをメンバーにする。既定でオン。load 80 以上・social を断るリレーを除き、load が低い順に 3 台を選んでつなぐ。'),
(s9,'9. 表示の設定','文字サイズを5段階から選ぶ（iOS の設定に合わせることもできる）。投稿は下の入力欄から（既定）か＋ボタンかを選ぶ。時刻は絶対時刻・秒まで表示が既定で、相対時刻は選択式。'),
(s2,'2\'. チャンネル（ライトモード）','同じ画面の明るい配色。端末の設定に合わせて切り替える。')]
html='<!doctype html><html lang="ja"><head><meta charset="utf-8"><title>nosnya 画面デザイン</title><link rel="stylesheet" href="mock.css"></head><body>'
html+='<h1>nosnya — 画面デザイン v0.5</h1><div class="sub">パブリックチャット（NIP-28）中心の軽量 Nostr クライアント · iPhone 15 Pro (390×844) · ダーク基調</div><div class="row">'
for i,(s,c,d) in enumerate(screens):
    html+=phone(s,c,d,light=(i==10))
html+='</div></body></html>'
open('index.html','w').write(html)
