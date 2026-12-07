# rosier: ru strings (Project Fluent). See locales/en.ftl for the reference.

app-title = Rosier
app-generic = Просмотр фото и видео
app-description = Быстрый просмотр огромных папок с фото и видео. До четырёх одновременно.

onboard-folders-title = Где ваши фото и видео?
onboard-folders-body = Вложенные папки тоже учитываются. Добавить ещё можно позже.
onboard-folders-add = Добавить папку…
onboard-folders-none = Перетащите папки сюда или добавьте их ниже
onboard-folders-remove = Убрать
onboard-folders-register = Добавить rosier в меню приложений
onboard-folders-next = Открыть

side-library = Библиотека
side-all = Все файлы
side-favorites = Избранное
side-rated = 3 звезды и выше
side-continue = Продолжить просмотр
side-sources = Папки
side-hidden = Скрытые папки
side-hidden-files = Скрытые файлы
side-show = Показать снова
side-add = Добавить папку…

tool-sort-name = Имя
tool-sort-taken = Съёмка
tool-sort-date = Изменён
tool-sort-size = Размер
tool-view-grid = Обзор

grid-items = { $count ->
    [one] { $n } файл
    [few] { $n } файла
   *[many] { $n } файлов
}
grid-empty = Ничего не найдено.
grid-loading = Открытие библиотеки…
grid-unreadable = Не читается
grid-pick-banner = Нажмите на файл, чтобы воспроизвести его папку в панели { $n }
grid-pip-banner = Нажмите на файл, чтобы воспроизвести его в панели «картинка в картинке»
grid-pick-cancel = Отмена

pane-empty-title = Панель { $n } пуста
pane-empty-pick = Выбрать из библиотеки
pane-loading = Загрузка…
pane-error = Не удаётся воспроизвести файл
pane-secs = { $n } с

status-thumbs = Создание миниатюр ({ $n })
status-rescan = Пересканировано: новых { $added }, пропало { $gone }
status-index-error = Не удалось прочитать медиатеку: { $error }
status-rescan-error = Не удалось пересканировать: { $error }

help-title = Сочетания клавиш
help-browse = Библиотека
help-player = Плеер
help-video = Видео
help-move = Перемещение выделения
help-page = Страница вверх или вниз
help-open = Открыть
help-fav = В избранное
help-rate = Звёзды; Ctrl+0 снимает
help-tiles = Размер плиток
help-sidebar = Показать или скрыть боковую панель
help-split = 1, 2 или 4 панели
help-play = Воспроизведение, пауза, слайд-шоу
help-prevnext = Предыдущий или следующий
help-firstlast = В начало или в конец
help-scroll = Прокрутка (вертикальная прокрутка)
help-zoom = Масштаб
help-book = Режим книги: одна или две страницы
help-zoomreset = По размеру панели или в натуральную величину
help-lockview = Сохранять масштаб для следующего снимка
help-info = Сведения о файле (Exif)
help-seek = Назад или вперёд на 10 с
help-frame = На кадр назад или вперёд
help-speed = Видео медленнее или быстрее; Backspace: обычная скорость
help-chapter = Предыдущая, следующая глава
help-subs = Субтитры
help-audio = Звуковая дорожка
help-volume = Громкость
help-wheelbar = Над шкалой или громкостью: ±5 с, ±5
help-mute = Выключить или включить звук этой панели
help-interval = Интервал слайд-шоу
help-nextpane = Следующая панель
help-syncview = Масштаб и сдвиг во всех панелях вместе
help-shuffle = Случайный порядок
help-pip = Картинка в картинке
help-full = Полный экран
help-back = Назад в библиотеку
help-close = Нажмите ? или Esc, чтобы закрыть
tracks-audio = Звук
tracks-subs = Субтитры
tracks-off = Выкл.
tracks-n = Дорожка { $n }
tracks-unknown = Неизвестный язык
sponsor-title = Поддержать rosier
sponsor-body = rosier — бесплатная программа с открытым исходным кодом. Если она вам полезна, вы можете поддержать её разработку на GitHub Sponsors.
sponsor-open = Открыть GitHub Sponsors
sponsor-close = Закрыть
remove-title = Убрать «{ $name }» из библиотеки?
remove-body = Папка и её файлы остаются на диске. rosier забудет их звёзды, избранное и историю просмотра; повторное добавление папки их не вернёт.
remove-cancel = Отмена
remove-confirm = Убрать
tip-remove-folder = Убрать из библиотеки

key-wheel = Колесо
key-ctrl = Ctrl
key-space = Пробел
key-enter = Enter
key-esc = Esc
key-pgup = PgUp
key-pgdn = PgDn
info-camera = Камера
info-lens = Объектив
info-exposure = Экспозиция
info-taken = Снято
tip-prev = Назад
tip-next = Вперёд
tip-slideshow = Слайд-шоу
tip-fade = Плавная смена снимков в слайд-шоу
tip-tracks = Субтитры и звуковые дорожки
tip-speed = Скорость воспроизведения
tip-split1 = Одна панель
tip-split2stacked = Две панели, друг над другом
tip-split2side = Две панели, рядом
tip-split4 = Четыре панели
tip-photos = Только фото
tip-videos = Только видео
tip-language = Язык
fit-contain = Вписать
fit-cover = Заполнить
fit-stretch = Растянуть
fit-actual = Реальный размер
tip-fit = Как снимок заполняет панель
tip-book = Режим книги
motion-live = LIVE
book-off = По одному
book-single = Одна страница
book-spread = Разворот
book-comic = Комикс (обложка отдельно)
book-vertical = Вертикальная прокрутка
book-rtl = Справа налево
book-ltr = Слева направо
about-license = Распространяется по лицензии MIT.
about-third-party = Лицензии сторонних компонентов
about-source = Исходный код
