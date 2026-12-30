//! What the person sees or hears, in every language and in the order of `Language::ALL`.

use crate::language::Text;

#[rustfmt::skip]
pub const HOLD_A: Text = [
    "Hold A while you talk", "Mantén A mientras hablas", "Maintiens A pendant que tu parles", "Halte A, während du sprichst", "Tieni premuto A mentre parli", "Segure A enquanto fala", "Houd A vast terwijl je praat",
    "Trzymaj A, kiedy mówisz", "Konuşurken A'yı tut", "Держи A, пока говоришь", "Aを押しながら話してください", "说话时请按住A", "말하는 동안 A를 누르세요",
];

#[rustfmt::skip]
pub const CHAT_GONE: Text = [
    "That chat is gone", "Esa charla ya no está", "Ce chat n'existe plus", "Den Chat gibt es nicht mehr", "Quella chat non c'è più", "Esse chat não existe mais", "Die chat is er niet meer",
    "Tego czatu już nie ma", "O sohbet artık yok", "Этого чата больше нет", "その会話はもうありません", "该对话已不存在", "그 대화는 이제 없어요",
];

#[rustfmt::skip]
pub const USAGE_LIMIT: Text = [
    "You've hit your usage limit", "Has llegado al límite de uso", "Tu as atteint ta limite d'usage", "Nutzungslimit erreicht", "Hai raggiunto il limite di utilizzo", "Você atingiu o limite de uso", "Je gebruikslimiet is bereikt",
    "Osiągnięto limit użycia", "Kullanım sınırına ulaştın", "Лимит использования исчерпан", "使用量の上限に達しました", "已达到使用上限", "사용 한도에 도달했어요",
];

#[rustfmt::skip]
pub const SIGN_IN: Text = [
    "Sign in on your computer", "Inicia sesión en tu ordenador", "Connecte-toi sur ton ordinateur", "Melde dich am Computer an", "Accedi sul tuo computer", "Faça login no seu computador", "Log in op je computer",
    "Zaloguj się na komputerze", "Bilgisayarında oturum aç", "Войди в аккаунт на компьютере", "PCでログインしてください", "请在电脑上登录", "컴퓨터에서 로그인하세요",
];

#[rustfmt::skip]
pub const FAILED: Text = [
    "Something failed on the computer", "Algo ha fallado en el ordenador", "Erreur sur l'ordinateur", "Fehler auf dem Computer", "Errore sul computer", "Algo falhou no computador", "Er ging iets mis op de computer",
    "Błąd na komputerze", "Bilgisayarda bir hata oldu", "Ошибка на компьютере", "PCで問題が発生しました", "电脑出现问题", "컴퓨터에 문제가 생겼어요",
];

#[rustfmt::skip]
pub const NOT_HEARD: Text = [
    "I didn't catch that", "No te he oído bien", "Je n'ai pas bien entendu", "Das habe ich nicht verstanden", "Non ho sentito bene", "Não ouvi direito", "Dat verstond ik niet",
    "Nie dosłyszałem", "Seni iyi duyamadım", "Не расслышал", "よく聞き取れませんでした", "没有听清", "잘 못 들었어요",
];

#[rustfmt::skip]
pub const GETTING_VOICE: Text = [
    "Downloading the voice", "Descargando la voz", "Téléchargement de la voix", "Stimme wird geladen", "Scarico la voce", "Baixando a voz", "Stem downloaden",
    "Pobieram głos", "Ses indiriliyor", "Загружаю голос", "音声をダウンロード中", "正在下载语音", "음성 다운로드 중",
];

#[rustfmt::skip]
pub const READING: Text = [
    "Reading", "Leyendo", "Lecture", "Ich lese", "Leggo", "Lendo", "Lezen",
    "Czytam", "Okuyorum", "Читаю", "読んでいます", "正在阅读", "읽는 중",
];

#[rustfmt::skip]
pub const FINDING_FILES: Text = [
    "Finding files", "Buscando archivos", "Recherche de fichiers", "Dateien suchen", "Cerco i file", "Procurando arquivos", "Bestanden zoeken",
    "Szukam plików", "Dosyalar aranıyor", "Ищу файлы", "ファイルを探しています", "正在查找文件", "파일 찾는 중",
];

#[rustfmt::skip]
pub const SEARCHING_FILES: Text = [
    "Searching files", "Buscando en archivos", "Recherche dans les fichiers", "Dateien durchsuchen", "Cerco nei file", "Buscando nos arquivos", "In bestanden zoeken",
    "Przeszukuję pliki", "Dosyalarda aranıyor", "Ищу в файлах", "ファイルを検索中", "正在搜索文件", "파일 검색 중",
];

#[rustfmt::skip]
pub const LOOKING_AT_FILES: Text = [
    "Looking at files", "Mirando archivos", "Lecture des fichiers", "Dateien ansehen", "Guardo i file", "Olhando arquivos", "Bestanden bekijken",
    "Przeglądam pliki", "Dosyalara bakılıyor", "Смотрю файлы", "ファイルを確認中", "正在查看文件", "파일 확인 중",
];

#[rustfmt::skip]
pub const CHANGING_FILES: Text = [
    "Changing files", "Cambiando archivos", "Modification des fichiers", "Dateien ändern", "Modifico i file", "Alterando arquivos", "Bestanden wijzigen",
    "Zmieniam pliki", "Dosyalar değiştiriliyor", "Меняю файлы", "ファイルを変更中", "正在修改文件", "파일 수정 중",
];

#[rustfmt::skip]
pub const SEARCHING_WEB: Text = [
    "Searching the web", "Buscando en internet", "Recherche sur le web", "Im Internet suchen", "Cerco su internet", "Buscando na internet", "Zoeken op internet",
    "Szukam w internecie", "İnternette aranıyor", "Ищу в интернете", "ウェブを検索中", "正在搜索网络", "웹 검색 중",
];

#[rustfmt::skip]
pub const WORKING: Text = [
    "Working", "Trabajando", "Au travail", "Ich arbeite", "Al lavoro", "Trabalhando", "Bezig",
    "Pracuję", "Çalışıyorum", "Работаю", "作業中", "正在处理", "작업 중",
];

#[rustfmt::skip]
pub const NOW: Text = [
    "now", "ahora", "maintenant", "jetzt", "adesso", "agora", "nu",
    "teraz", "şimdi", "сейчас", "今", "刚刚", "지금",
];

#[rustfmt::skip]
pub const MINUTES: Text = [
    " min", " min", " min", " Min.", " min", " min", " min",
    " min", " dk", " мин", "分前", "分钟前", "분 전",
];

#[rustfmt::skip]
pub const HOURS: Text = [
    " h", " h", " h", " Std.", " h", " h", " u",
    " godz.", " sa", " ч", "時間前", "小时前", "시간 전",
];

#[rustfmt::skip]
pub const YESTERDAY: Text = [
    "yesterday", "ayer", "hier", "gestern", "ieri", "ontem", "gisteren",
    "wczoraj", "dün", "вчера", "昨日", "昨天", "어제",
];

#[rustfmt::skip]
pub const DAYS: Text = [
    " days", " días", " jours", " Tage", " giorni", " dias", " dagen",
    " dni", " gün", " дн.", "日前", "天前", "일 전",
];

#[rustfmt::skip]
pub const A_LINK: Text = [
    "a link", "un enlace", "un lien", "ein Link", "un link", "um link", "een link",
    "link", "bir bağlantı", "ссылка", "リンク", "一个链接", "링크",
];

#[rustfmt::skip]
pub const ANSWER_IN: Text = [
    "From now on, answer in English.", "Desde ahora responde en español.", "À partir de maintenant, réponds en français.", "Antworte ab jetzt auf Deutsch.", "Da ora in poi rispondi in italiano.", "A partir de agora, responda em português do Brasil.", "Antwoord vanaf nu in het Nederlands.",
    "Od teraz odpowiadaj po polsku.", "Bundan sonra Türkçe cevap ver.", "С этого момента отвечай по-русски.", "これからは日本語で答えてください。", "从现在起请用简体中文回答。", "이제부터 한국어로 대답하세요.",
];
