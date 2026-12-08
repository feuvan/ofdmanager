import {
  FileCheck2,
  FileDown,
  FileText,
  FolderOpen,
  Languages,
  Layers,
  LoaderCircle,
  PanelRightClose,
  PanelRightOpen,
  Printer,
  Search,
  ShieldAlert,
  ShieldQuestion,
  SidebarClose,
  SidebarOpen,
} from "lucide-react";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { useI18nStore, useT } from "@/lib/i18n";
import { useViewerStore } from "@/stores/viewer-store";

export function DocumentHeader() {
  const document = useViewerStore((state) => state.document);
  const verification = useViewerStore((state) => state.verification);
  const sidebarOpen = useViewerStore((state) => state.sidebarOpen);
  const inspectorOpen = useViewerStore((state) => state.inspectorOpen);
  const exporting = useViewerStore((state) => state.exporting);
  const printing = useViewerStore((state) => state.printing);
  const batchRunning = useViewerStore((state) => state.batchRunning);
  const openSelectedDocument = useViewerStore(
    (state) => state.openSelectedDocument,
  );
  const openExportDialog = useViewerStore((state) => state.openExportDialog);
  const openBatchQueue = useViewerStore((state) => state.openBatchQueue);
  const openSearch = useViewerStore((state) => state.openSearch);
  const printCurrentDocument = useViewerStore(
    (state) => state.printCurrentDocument,
  );
  const toggleSidebar = useViewerStore((state) => state.toggleSidebar);
  const toggleInspector = useViewerStore((state) => state.toggleInspector);
  const locale = useI18nStore((state) => state.locale);
  const toggleLocale = useI18nStore((state) => state.toggleLocale);
  const t = useT();

  const renderSignatureBadge = () => {
    if (!document || document.signatureCount === 0) {
      return null;
    }
    if (!verification) {
      return (
        <Badge variant="outline" className="mr-2 hidden xl:inline-flex">
          <ShieldQuestion className="size-3" />
          {t.sigUnverified(document.signatureCount)}
        </Badge>
      );
    }
    const allIntegrity = verification.every((r) => r.integrityOk);
    const allCrypto = verification.every((r) => r.cryptoStatus === "verified");
    const anyRevoked = verification.some(
      (r) => r.trustStatus === "certRevoked",
    );
    const allTrusted = verification.every((r) => r.trustStatus === "trusted");

    if (!allIntegrity || !allCrypto || anyRevoked) {
      return (
        <Badge variant="destructive" className="mr-2 hidden xl:inline-flex">
          <ShieldAlert className="size-3" />
          {t.sigInvalid}
        </Badge>
      );
    }
    if (allTrusted) {
      return (
        <Badge variant="success" className="mr-2 hidden xl:inline-flex">
          <FileCheck2 className="size-3" />
          {t.sigTrusted}
        </Badge>
      );
    }
    return (
      <Badge variant="warning" className="mr-2 hidden xl:inline-flex">
        <FileCheck2 className="size-3" />
        {t.sigUntrustedCa}
      </Badge>
    );
  };

  return (
    <header className="window-drag-region grid h-16 shrink-0 grid-cols-[1fr_auto_1fr] items-center border-b border-border/80 bg-background/92 px-4 backdrop-blur-xl">
      <div className="flex min-w-0 items-center gap-1.5">
        <Button
          variant="ghost"
          size="icon"
          onClick={toggleSidebar}
          aria-label={
            sidebarOpen ? t.toggleSidebarCollapse : t.toggleSidebarExpand
          }
          title={sidebarOpen ? t.toggleSidebarCollapse : t.toggleSidebarExpand}
        >
          {sidebarOpen ? <SidebarClose /> : <SidebarOpen />}
        </Button>
        <div className="mx-0.5 h-7 w-px bg-border" />
        <Button
          variant="outline"
          size="sm"
          onClick={() => void openSelectedDocument()}
          disabled={exporting}
          className="bg-background/60"
        >
          <FolderOpen />
          {t.open}
        </Button>
        <Button
          size="sm"
          onClick={openExportDialog}
          disabled={!document || exporting}
        >
          <FileDown />
          {exporting ? t.exporting : t.exportPdf}
        </Button>
        <Button
          variant="outline"
          size="sm"
          onClick={() => openBatchQueue()}
          className="hidden bg-background/60 md:inline-flex"
          title={t.batchTooltip}
        >
          <Layers />
          {batchRunning ? t.batchRunning : t.batch}
        </Button>
      </div>

      <div className="flex min-w-0 items-center gap-3 px-6">
        <div className="grid size-9 shrink-0 place-items-center rounded-xl bg-primary text-primary-foreground shadow-sm shadow-primary/20">
          <FileText className="size-4.5" strokeWidth={2.2} />
        </div>
        <div className="min-w-0 text-center">
          <div className="flex items-center justify-center gap-2">
            <h1 className="max-w-[340px] truncate text-sm font-semibold tracking-[-0.01em]">
              {document?.fileName ?? "OFD Manager"}
            </h1>
            {document && (
              <Badge variant="outline" className="hidden sm:inline-flex">
                OFD
              </Badge>
            )}
          </div>
          <p className="mt-0.5 truncate text-[11px] text-muted-foreground">
            {document
              ? t.pagesCreator(
                  document.pageCount,
                  document.author ?? document.creator ?? t.unknownCreator,
                )
              : t.appTagline}
          </p>
        </div>
      </div>

      <div className="flex items-center justify-end gap-1">
        {renderSignatureBadge()}
        <Button
          variant="ghost"
          size="sm"
          onClick={toggleLocale}
          aria-label={t.switchLanguage}
          title={t.switchLanguage}
          className="px-2 font-mono text-[11px]"
        >
          <Languages className="size-3.5" />
          {locale === "zh-CN" ? "EN" : "中"}
        </Button>
        <Button
          variant="ghost"
          size="icon"
          onClick={openSearch}
          disabled={!document}
          aria-label={t.searchTooltip}
          title={t.searchTooltip}
        >
          <Search />
        </Button>
        <Button
          variant="ghost"
          size="icon"
          onClick={() => void printCurrentDocument()}
          disabled={!document || printing}
          aria-label={t.printTooltip}
          title={t.printTooltip}
        >
          {printing ? <LoaderCircle className="animate-spin" /> : <Printer />}
        </Button>
        <Button
          variant="ghost"
          size="icon"
          onClick={toggleInspector}
          aria-label={
            inspectorOpen ? t.toggleInspectorCollapse : t.toggleInspectorExpand
          }
          title={
            inspectorOpen ? t.toggleInspectorCollapse : t.toggleInspectorExpand
          }
        >
          {inspectorOpen ? <PanelRightClose /> : <PanelRightOpen />}
        </Button>
      </div>
    </header>
  );
}
