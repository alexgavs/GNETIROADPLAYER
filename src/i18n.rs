#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Lang {
    En,
    He,
    #[default]
    Ru,
}
impl Lang {
    pub fn index(self) -> usize {
        match self {
            Self::En => 0,
            Self::He => 1,
            Self::Ru => 2,
        }
    }
    pub fn from_index(n: usize) -> Self {
        match n {
            0 => Self::En,
            1 => Self::He,
            _ => Self::Ru,
        }
    }
    pub fn show(self, key: &str) -> String {
        self.text(key).to_owned()
    }
    pub fn text(self, key: &str) -> &'static str {
        let values=match key{
            "open"=>["Open recording…","פתיחת הקלטה…","Открыть запись…"],
            "play"=>["Play","ניגון","Играть"],"pause"=>["Pause","השהיה","Пауза"],
            "export"=>["Export MP4","ייצוא MP4","Экспорт MP4"],
            "layout"=>["All cameras","כל המצלמות","Все камеры"],
            "front"=>["Front camera","מצלמה קדמית","Передняя камера"],
            "camera2"=>["Camera 2","מצלמה 2","Камера 2"],"camera3"=>["Camera 3","מצלמה 3","Камера 3"],
            "back"=>["−10 sec","−10 שנ׳","−10 с"],"forward"=>["+10 sec","+10 שנ׳","+10 с"],
            "sound_on"=>["Sound on","שמע פעיל","Звук: вкл"],"sound_off"=>["Muted","ללא שמע","Звук: выкл"],
            "map"=>["Map / sensors","מפה / חיישנים","Карта / датчики"],
            "drive"=>["Select drive…","בחירת כונן…","Выберите диск…"],
            "browse"=>["Browse…","עיון…","Обзор…"],
            "scan"=>["Scan drive","סריקת כונן","Найти записи"],
            "records"=>["Recordings","הקלטות","Записи"],
            "ready"=>["Ready · insert an SD card or open a recording","מוכן · הכניסו כרטיס SD או פתחו הקלטה","Готов · вставьте SD-карту или откройте запись"],
            "empty"=>["Open JDR, IVS or MP4.\n\nDrop a recording here, or select a drive. The player finds recording folders automatically.","פתחו JDR, IVS או MP4.\n\nגררו הקלטה לחלון או בחרו כונן. הנגן ימצא את תיקיות ההקלטות אוטומטית.","Откройте JDR, IVS или MP4.\n\nПеретащите запись в окно или выберите диск. Плеер сам найдёт папки с записями."],
            "preparing"=>["Preparing recording…","מכין את ההקלטה…","Подготовка записи…"],
            "preparing_detail"=>["Reading packets and preparing cameras…\n\nThe original recording stays unchanged.","קורא נתונים ומכין את המצלמות…\n\nההקלטה המקורית נשמרת ללא שינוי.","Чтение пакетов и подготовка камер…\n\nИсходная запись остаётся без изменений."],
            "playing"=>["Playing · Space: pause · arrows: ±10 s · double-click: full screen","ניגון · רווח: השהיה · חצים: ±10 שנ׳ · לחיצה כפולה: מסך מלא","Воспроизведение · пробел: пауза · стрелки: ±10 с · двойной щелчок: полный экран"],
            "failed"=>["Could not open recording","לא ניתן לפתוח את ההקלטה","Не удалось открыть запись"],
            "error"=>["Playback error","שגיאת ניגון","Ошибка воспроизведения"],
            "ended"=>["End of recording · select another recording","סוף ההקלטה · בחרו הקלטה אחרת","Конец записи · выберите другую запись"],
            "decode_error"=>["Decoder error. Check libVLC and codecs.","שגיאת פענוח. בדקו את libVLC ואת רכיבי הפענוח.","Ошибка декодирования. Проверьте libVLC и кодеки."],
            "wait"=>["Wait for preparation to finish, then close the player.","המתינו לסיום ההכנה ולאחר מכן סגרו את הנגן.","Дождитесь завершения подготовки и закройте плеер."],
            "scan_progress"=>["Looking for recording folders…","מחפש תיקיות הקלטה…","Поиск папок с записями…"],
            "camera_empty"=>["Camera footage is not loaded","לא נטען וידאו מהמצלמה","Видео камеры не загружено"],
            "privacy_demo"=>["Privacy-safe demonstration. No camera footage, people, vehicle plates or personal routes.","הדגמה ללא מידע אישי. ללא וידאו, אנשים, לוחיות רישוי או מסלולים אישיים.","Демонстрация без личных данных. Без видео, людей, номеров машин и личных маршрутов."],
            "drive_unavailable"=>["The drive is unavailable or no memory card is inserted.","הכונן אינו זמין או שלא הוכנס כרטיס זיכרון.","Диск недоступен или карта памяти не вставлена."],
            "scan_empty"=>["No recordings found. Open a file or choose another drive.","לא נמצאו הקלטות. פתחו קובץ או בחרו כונן אחר.","Записи не найдены. Откройте файл или выберите другой диск."],
            "scan_partial"=>["Search limit reached. Open a file in the recording folder.","הסריקה הגיעה למגבלה. פתחו קובץ מתוך תיקיית ההקלטות.","Достигнут предел поиска. Откройте файл из папки записей."],
            "header_bad"=>["Missing header · recovered from packets","כותרת חסרה · שוחזר מחבילות הנתונים","Заголовок повреждён · чтение по пакетам"],
            "header_good"=>["Original JDR / IVS recording","הקלטת JDR / IVS מקורית","Оригинальная запись JDR / IVS"],
            "gps_none"=>["No valid GPS fix","אין מיקום GPS תקין","Нет достоверных координат GPS"],
            "sensor_none"=>["No G-sensor samples","אין נתוני חיישן תאוצה","Нет данных G-сенсора"],
            "format"=>["Choose a JDR, IVS, RUN or MP4 recording.","בחרו הקלטת JDR, IVS, RUN או MP4.","Выберите запись JDR, IVS, RUN или MP4."],
            "export_exists"=>["Output files already exist. Choose a different name.","קובצי היעד כבר קיימים. בחרו שם אחר.","Файлы уже существуют. Выберите другое имя."],
            "exported"=>["Cameras exported","המצלמות יוצאו","Камеры сохранены"],
            "mp4"=>["MP4 recording","הקלטת MP4","Запись MP4"],
            "map_unavailable"=>["No GPS or G-sensor data in this recording.","אין בהקלטה זו נתוני GPS או חיישן תאוצה.","В этой записи нет данных GPS и G-сенсора."],
            "map_subtitle"=>["Route & G-sensor","מסלול וחיישן תאוצה","Маршрут и G-сенсор"],
            "demo"=>["Demonstration · synthetic route","הדגמה · מסלול מדומה","Демонстрация · вымышленный маршрут"],
            "fit"=>["Whole route","כל המסלול","Весь маршрут"],
            "follow"=>["Follow","מעקב","Следовать"],
            "chart"=>["G-sensor · raw units","חיישן תאוצה · יחידות מקוריות","G-сенсор · исходные единицы"],
            "hint"=>["Click the graph or route to seek. Map tiles require internet.","לחצו על הגרף או המסלול כדי לדלג בזמן. אריחי המפה דורשים אינטרנט.","Щёлкните по графику или маршруту для перемотки. Карта требует интернета."],
            "nofix"=>["No valid GPS fix at this time","אין מיקום GPS תקין בזמן זה","Нет достоверных координат в этот момент"],
            "nogps"=>["This recording has no valid GPS fixes","אין בהקלטה זו מיקומי GPS תקינים","В записи нет достоверных координат GPS"],
            "nosensor"=>["No G-sensor samples","אין נתוני חיישן תאוצה","Нет данных G-сенсора"],
            "kmh"=>["km/h","קמ״ש","км/ч"],
            "fix"=>["GPS position","מיקום GPS","Координаты GPS"],
            "offline"=>["Map tiles unavailable · route still shown","המפה אינה זמינה · המסלול עדיין מוצג","Карта недоступна · маршрут отображается"],
            "export_which"=>["Which camera to export?","איזו מצלמה לייצא?","Какую камеру сохранить?"],
            "all_cameras"=>["All cameras (one file per camera)","כל המצלמות (קובץ לכל מצלמה)","Все камеры (по файлу на камеру)"],
            "save"=>["Save…","שמירה…","Сохранить…"],
            "cancel"=>["Cancel","ביטול","Отмена"],
            "exporting"=>["Exporting MP4…","מייצא MP4…","Сохранение MP4…"],
            _=>["JDR Player","JDR Player","JDR Player"],
        };
        values[self.index()]
    }
}
