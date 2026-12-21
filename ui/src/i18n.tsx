import { createContext, useCallback, useContext, useEffect, useState, type ReactNode } from "react";

export type Lang = "en" | "tr";

/** Turkish strings keyed by their English source text. Missing keys fall back to English. */
const TR: Record<string, string> = {
  // Table columns and ranks
  Domain: "Âlem üstü",
  Kingdom: "Âlem",
  Phylum: "Şube",
  Class: "Sınıf",
  Order: "Takım",
  Family: "Familya",
  Genus: "Cins",
  Species: "Tür",
  "Total reads": "Toplam okuma",
  "Mean identity %": "Ort. benzerlik %",
  Status: "Durum",
  "Bases in": "Gelen baz",
  "N50 in": "Gelen N50",
  "Reads after QC": "KK sonrası okuma",
  "N50 after QC": "KK sonrası N50",
  "Host reads": "Konak okuma",
  "Host %": "Konak %",
  "Reads searched": "Aranan okuma",
  "Reads with hit": "Eşleşen okuma",
  "Classified %": "Sınıflanan %",
  Error: "Hata",
  Read: "Okuma",
  Length: "Uzunluk",
  "Mean Q": "Ort. Q",
  "Best identity %": "En iyi benzerlik %",
  "Best query cov %": "En iyi sorgu kapsamı %",
  "Best E-value": "En iyi E-değeri",
  "Best accession": "En iyi erişim no",
  "Best subject title": "En iyi hedef başlığı",
  "Assigned taxid": "Atanan taxid",
  "Assigned taxon": "Atanan takson",
  "Assigned rank": "Atanan basamak",
  "Hit #": "Eşleşme #",
  Accession: "Erişim no",
  "Subject title": "Hedef başlığı",
  "Identity %": "Benzerlik %",
  "Aln length": "Hizalama uzunluğu",
  Mismatches: "Uyumsuzluk",
  "Gap opens": "Boşluk açılışı",
  "Q start": "S başlangıç",
  "Q end": "S bitiş",
  "S start": "H başlangıç",
  "S end": "H bitiş",
  "E-value": "E-değeri",
  Bitscore: "Bitscore",
  "Read length": "Okuma uzunluğu",
  "Subject length": "Hedef uzunluğu",
  "Query cov %": "Sorgu kapsamı %",
  "HSP cov %": "HSP kapsamı %",
  Taxid: "Taxid",
  "Scientific name": "Bilimsel ad",
  "No hit": "Eşleşme yok",
  "Unassigned at species level": "Tür düzeyinde atanmamış",
  "Unassigned at genus level": "Cins düzeyinde atanmamış",
  "Unassigned at family level": "Familya düzeyinde atanmamış",
  "Unassigned at order level": "Takım düzeyinde atanmamış",
  "Unassigned at class level": "Sınıf düzeyinde atanmamış",
  "Unassigned at phylum level": "Şube düzeyinde atanmamış",
  "Unassigned at kingdom level": "Âlem düzeyinde atanmamış",
  "Unassigned at domain level": "Âlem üstü düzeyinde atanmamış",
  "Reads from {min} bp": "{min} bp ve üzeri okumalar",
  "up to {max} bp": "en fazla {max} bp",
  "minimum mean quality {q}": "en düşük ortalama kalite {q}",
  "at most {n} reads per sample": "örnek başına en fazla {n} okuma",
  "all reads": "tüm okumalar",
  "{index}, at least {a} shared k-mers and a shared fraction of {r}":
    "{index}, en az {a} ortak k-mer ve {r} ortak oran",
  "{db} with {task}, E-value up to {e}, {n} hits kept per read":
    "{db}, {task}, E-değeri en fazla {e}, okuma başına {n} eşleşme",
  "Add host index file": "Konak indeksi dosyası ekle",
  // Shell
  "{n} sample": "{n} örnek",
  "{n} samples": "{n} örnek",
  "New run": "Yeni analiz",
  Runs: "Analizler",
  Databases: "Veritabanları",
  Settings: "Ayarlar",
  "No runs yet": "Henüz analiz yok",
  "Light theme": "Açık tema",
  "Dark theme": "Koyu tema",
  Language: "Dil",
  Theme: "Tema",
  Light: "Açık",
  Dark: "Koyu",
  System: "Sistem",
  // Status
  "Not started": "Başlamadı",
  Running: "Çalışıyor",
  Finished: "Tamamlandı",
  Stopped: "Durduruldu",
  Failed: "Başarısız",
  Done: "Bitti",
  Waiting: "Sırada",
  // Run view
  Stop: "Durdur",
  Resume: "Devam et",
  Start: "Başlat",
  "Export to Excel": "Excel'e aktar",
  "Save table as TSV": "Tabloyu TSV olarak kaydet",
  Delete: "Sil",
  "Reads in": "Gelen okuma",
  "Host removed": "Konak çıkarıldı",
  Classified: "Sınıflandırılan",
  Taxa: "Takson",
  Database: "Veritabanı",
  Summary: "Özet",
  Samples: "Örnekler",
  Reads: "Okumalar",
  Hits: "Eşleşmeler",
  "Identity ≥": "Benzerlik ≥",
  "Query cover ≥": "Sorgu kapsamı ≥",
  "Alignment ≥": "Hizalama ≥",
  "E-value ≤": "E-değeri ≤",
  "Bitscore ≥": "Bitscore ≥",
  "Top hits": "En iyi eşleşme",
  "LCA range": "LCA aralığı",
  "Min reads": "En az okuma",
  Rank: "Basamak",
  Reset: "Sıfırla",
  "Applying filters…": "Filtreler uygulanıyor…",
  "{n} row": "{n} satır",
  "{n} rows": "{n} satır",
  "Click a column header to sort. Select cells and press Ctrl+C to copy.":
    "Sıralamak için sütun başlığına tıklayın. Kopyalamak için hücreleri seçip Ctrl+C'ye basın.",
  "Taxonomy is missing for this run; lineage columns are empty.":
    "Bu analizde taksonomi yok; soy sütunları boş.",
  "Loading results…": "Sonuçlar yükleniyor…",
  "Results are available when the run has finished.": "Sonuçlar analiz bitince görünür.",
  "Hits within this percent of the best bitscore are combined into their common ancestor":
    "En iyi bitscore'a bu yüzde kadar yakın eşleşmeler ortak atalarında birleştirilir",
  "Hide taxa with fewer reads than this in every sample": "Her örnekte bundan az okuması olan taksonları gizle",
  "Hits kept per read after filtering, best first": "Filtreden sonra okuma başına tutulan eşleşme, en iyisi önce",
  // Progress
  "Sample {i} of {n}": "Örnek {i} / {n}",
  "Adding taxonomy to all hits": "Tüm eşleşmelere taksonomi ekleniyor",
  "Starting…": "Başlatılıyor…",
  "Read QC": "Okuma kalite kontrolü",
  "Host depletion": "Konak temizleme",
  Subsampling: "Alt örnekleme",
  BLAST: "BLAST",
  Taxonomy: "Taksonomi",
  "{done} of {total} reads searched": "{done} / {total} okuma arandı",
  "You can close this window. A stopped run resumes from the last finished BLAST batch.":
    "Bu pencereyi kapatabilirsiniz. Durdurulan analiz son tamamlanan BLAST grubundan devam eder.",
  Sample: "Örnek",
  State: "Durum",
  // Delete / export dialogs
  "Delete run": "Analizi sil",
  Cancel: "Vazgeç",
  'Delete "{name}" and all its results? Input FASTQ files are not touched.':
    "“{name}” ve tüm sonuçları silinsin mi? Girdi FASTQ dosyalarına dokunulmaz.",
  "The workbook uses the current filters. It always contains Summary, Samples and Parameters.":
    "Çalışma kitabı mevcut filtreleri kullanır. Özet, Örnekler ve Parametreler sayfaları her zaman bulunur.",
  "Reads sheet ({n} rows)": "Okumalar sayfası ({n} satır)",
  "Hits sheet ({n} rows)": "Eşleşmeler sayfası ({n} satır)",
  "Hits exceed Excel's row limit and will be split over several sheets. Save the Hits table as TSV for a single file.":
    "Eşleşmeler Excel satır sınırını aşıyor ve birden çok sayfaya bölünecek. Tek dosya için Eşleşmeler tablosunu TSV olarak kaydedin.",
  "Choose file and export": "Dosya seç ve aktar",
  "Exporting…": "Aktarılıyor…",
  "Saved {path}": "{path} kaydedildi",
  "Exported {n} rows to {path}": "{n} satır {path} dosyasına aktarıldı",
  // New run
  "Choose reads": "Okumaları seç",
  "Quality and host": "Kalite ve konak",
  Search: "Arama",
  Review: "Gözden geçir",
  Back: "Geri",
  Next: "İleri",
  "Start run": "Analizi başlat",
  "Starting run…": "Analiz başlatılıyor…",
  "Drop a folder or FASTQ files here": "Bir klasörü veya FASTQ dosyalarını buraya bırakın",
  "A run folder, fastq_pass, barcode folders or single .fastq / .fastq.gz files":
    "Bir analiz klasörü, fastq_pass, barkod klasörleri veya tek .fastq / .fastq.gz dosyaları",
  "Choose folder": "Klasör seç",
  "Choose files": "Dosya seç",
  "{n} of {m} samples selected": "{n} / {m} örnek seçili",
  "Sample name": "Örnek adı",
  Files: "Dosya",
  Source: "Kaynak",
  "unclassified reads": "sınıflanmamış okumalar",
  "Sample names must be unique.": "Örnek adları benzersiz olmalı.",
  "and {n} more": "ve {n} tane daha",
  "Minimum read length": "En kısa okuma uzunluğu",
  "Maximum read length": "En uzun okuma uzunluğu",
  "Minimum mean quality": "En düşük ortalama kalite",
  "Limit reads per sample": "Örnek başına okuma sınırı",
  "Reads shorter than this are not searched.": "Bundan kısa okumalar aranmaz.",
  "Empty means no limit.": "Boş bırakılırsa sınır yok.",
  "0 keeps all reads. ONT fastq_pass reads are already Q8–10 or higher.":
    "0 tüm okumaları tutar. ONT fastq_pass okumaları zaten Q8–10 ve üzeridir.",
  "Randomly picks this many non-host reads per sample. Off by default.":
    "Her örnekten bu kadar konak dışı okumayı rastgele seçer. Varsayılan olarak kapalı.",
  "Remove host and DCS reads before BLAST": "BLAST'tan önce konak ve DCS okumalarını çıkar",
  "Host index": "Konak indeksi",
  "Minimum shared k-mers": "En az ortak k-mer",
  "Minimum shared fraction": "En az ortak oran",
  "Absolute number of minimizer hits needed to call a read host.":
    "Bir okumanın konak sayılması için gereken minimizer eşleşme sayısı.",
  "Fraction of a read's minimizers that must match the host. For long ONT reads this decides most calls.":
    "Okumanın minimizer'larının konakla eşleşmesi gereken oranı. Uzun ONT okumalarında kararı çoğunlukla bu verir.",
  "Search mode": "Arama modu",
  "megablast: fast, highly similar sequences": "megablast: hızlı, çok benzer diziler",
  "dc-megablast: more divergent sequences": "dc-megablast: daha uzak diziler",
  "blastn: most sensitive, slowest": "blastn: en hassas, en yavaş",
  "E-value cutoff": "E-değeri eşiği",
  "Hits kept per read": "Okuma başına eşleşme",
  "CPU threads": "İşlemci çekirdeği",
  "0 uses all cores.": "0 tüm çekirdekleri kullanır.",
  "Taxonomy folder": "Taksonomi klasörü",
  "Run name": "Analiz adı",
  "Fix these before starting": "Başlamadan önce bunları düzeltin",
  "Open databases": "Veritabanlarını aç",
  off: "kapalı",
  on: "açık",
  "No limit": "Sınır yok",
  "Choose…": "Seç…",
  // Databases
  "Database folder": "Veritabanı klasörü",
  "Change folder": "Klasörü değiştir",
  "Find database disk": "Veritabanı diskini bul",
  "{size} free": "{size} boş",
  "BLAST databases": "BLAST veritabanları",
  "Host indexes": "Konak indeksleri",
  Name: "Ad",
  Release: "Sürüm",
  Sequences: "Dizi",
  Size: "Boyut",
  "Use for new runs": "Yeni analizlerde kullan",
  "In use": "Kullanımda",
  Use: "Kullan",
  "Check for updates": "Güncellemeleri denetle",
  "Up to date": "Güncel",
  "Update available: {date}": "Güncelleme var: {date}",
  Update: "Güncelle",
  "Download from NCBI": "NCBI'dan indir",
  Download: "İndir",
  "Import from disk": "Diskten içe aktar",
  "Downloading…": "İndiriliyor…",
  Checking: "Denetleniyor",
  "Loading databases…": "Veritabanları yükleniyor…",
  "No BLAST database found in this folder.": "Bu klasörde BLAST veritabanı bulunamadı.",
  "Taxonomy files": "Taksonomi dosyaları",
  "Names for BLAST (taxdb)": "BLAST adları (taxdb)",
  "Lineage (taxdump)": "Soy bilgisi (taxdump)",
  Missing: "Eksik",
  Ready: "Hazır",
  // Settings
  "Runs folder": "Analiz klasörü",
  "Runs and results are stored here, on this computer.": "Analizler ve sonuçlar bu bilgisayarda burada saklanır.",
  "Default for new runs. 0 uses all cores.": "Yeni analizler için varsayılan. 0 tüm çekirdekleri kullanır.",
  "Bundled tools": "Paketlenmiş araçlar",
  Tool: "Araç",
  Version: "Sürüm",
  Location: "Konum",
  "Save settings": "Ayarları kaydet",
  "Settings saved": "Ayarlar kaydedildi",
  Appearance: "Görünüm",
  Storage: "Depolama",
  Performance: "Performans",
  // Welcome
  "Start your first run": "İlk analizinizi başlatın",
  "Pick a folder of ONT reads. BlastApp removes host reads, searches the rest against your local database and builds a taxon table per barcode.":
    "ONT okumalarının olduğu bir klasör seçin. BlastApp konak okumalarını çıkarır, kalanları yerel veritabanında arar ve her barkod için takson tablosu oluşturur.",
};

interface Ctx {
  lang: Lang;
  setLang: (l: Lang) => void;
  t: (s: string, vars?: Record<string, string | number>) => string;
}

const LangContext = createContext<Ctx>({ lang: "en", setLang: () => {}, t: (s) => s });

export function LangProvider(props: { children: ReactNode }) {
  const [lang, setLangState] = useState<Lang>(() => (localStorage.getItem("blastapp.lang") as Lang) || "en");
  const setLang = useCallback((l: Lang) => {
    localStorage.setItem("blastapp.lang", l);
    setLangState(l);
  }, []);
  useEffect(() => {
    document.documentElement.lang = lang;
  }, [lang]);
  const t = useCallback(
    (s: string, vars?: Record<string, string | number>) => {
      let out = lang === "tr" ? (TR[s] ?? s) : s;
      if (vars) for (const [k, v] of Object.entries(vars)) out = out.split(`{${k}}`).join(String(v));
      return out;
    },
    [lang],
  );
  return <LangContext.Provider value={{ lang, setLang, t }}>{props.children}</LangContext.Provider>;
}

export const useI18n = () => useContext(LangContext);

/** Number formatting that follows the interface language. */
export function useFormat() {
  const { lang } = useI18n();
  const locale = lang === "tr" ? "tr-TR" : "en-US";
  return {
    count: (n: number) => n.toLocaleString(locale),
    decimal: (n: number, digits: number) =>
      n.toLocaleString(locale, { minimumFractionDigits: digits, maximumFractionDigits: digits }),
    date: (iso: string) => {
      const d = new Date(iso);
      return Number.isNaN(d.getTime()) ? iso : d.toLocaleString(locale, { dateStyle: "medium", timeStyle: "short" });
    },
    day: (iso: string) => {
      const d = new Date(iso);
      return Number.isNaN(d.getTime()) ? iso : d.toLocaleDateString(locale, { day: "numeric", month: "short", year: "numeric" });
    },
    bytes: (n: number) => {
      const u = ["B", "KB", "MB", "GB", "TB"];
      let i = 0;
      let v = n;
      while (v >= 1024 && i < u.length - 1) {
        v /= 1024;
        i++;
      }
      return `${v.toLocaleString(locale, { maximumFractionDigits: v < 10 ? 1 : 0 })} ${u[i]}`;
    },
  };
}
