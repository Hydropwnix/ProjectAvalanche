{ The folder page and everything Setup asks avalanche-setup. Pascal Script; texts in en.isl and de.isl. }

type
  { An answer: lines of name=value. }
  TAnswer = TArrayOfString;

var
  { The folder avalanche-setup has accepted, what it holds, and whether the player said yes to a strong warning. }
  Accepted: String;
  Consent: Boolean;
  Portable: Boolean;
  { What prepare said: a new install may be taken back, the files of 0.4.x have to go. }
  NewInstall, OldFiles: Boolean;
  Installed: Boolean;
  { The player has switched our links off, or his settings cannot be read. }
  LinksOff: Boolean;
  HelperFailure: String;
  FoundPage: TInputOptionWizardPage;
  FoundFolders: TArrayOfString;

{ The first value called Name, or ''. }
function Value(const Answer: TAnswer; const Name: String): String;
var
  I: Integer;
begin
  Result := '';
  for I := 0 to GetArrayLength(Answer) - 1 do
    if Pos(Name + '=', Answer[I]) = 1 then begin
      Result := Copy(Answer[I], Length(Name) + 2, Length(Answer[I]));
      Exit;
    end;
end;

{ Every value called Name. }
function Values(const Answer: TAnswer; const Name: String): TArrayOfString;
var
  I: Integer;
begin
  SetArrayLength(Result, 0);
  for I := 0 to GetArrayLength(Answer) - 1 do
    if Pos(Name + '=', Answer[I]) = 1 then begin
      SetArrayLength(Result, GetArrayLength(Result) + 1);
      Result[GetArrayLength(Result) - 1] := Copy(Answer[I], Length(Name) + 2, Length(Answer[I]));
    end;
end;

{ A path as one word of a command line: a backslash before the closing quote would take the quote away. }
function Quoted(const Path: String): String;
begin
  Result := Path;
  if Copy(Result, Length(Result), 1) = '\' then
    Result := Result + '\';
  Result := '"' + Result + '"';
end;

{ avalanche-setup asked; '' in HelperFailure when it answered. }
function Ask(const Words: String): TAnswer;
var
  Code: Integer;
  Output: TExecOutput;
  I: Integer;
begin
  HelperFailure := '';
  SetArrayLength(Result, 0);
  try
    if not FileExists(ExpandConstant('{tmp}\avalanche-setup.exe')) then
      ExtractTemporaryFile('avalanche-setup.exe');
    if not ExecAndCaptureOutput(ExpandConstant('{tmp}\avalanche-setup.exe'), Words, '', SW_HIDE, ewWaitUntilTerminated,
      Code, Output) then
      HelperFailure := SysErrorMessage(Code)
    else if (Code <> 0) or Output.Error or (GetArrayLength(Output.StdOut) = 0) then begin
      HelperFailure := 'avalanche-setup: ' + IntToStr(Code);
      for I := 0 to GetArrayLength(Output.StdErr) - 1 do
        HelperFailure := HelperFailure + #13#10 + Output.StdErr[I];
    end else
      Result := Output.StdOut;
  except
    HelperFailure := GetExceptionMessage;
  end;
  Log('avalanche-setup ' + Words);
  for I := 0 to GetArrayLength(Result) - 1 do
    Log('  ' + Result[I]);
  if HelperFailure <> '' then
    Log('  failed: ' + HelperFailure);
end;

function Megabytes(const Bytes: String; const Up: Boolean): String;
var
  Whole: Int64;
begin
  Whole := StrToInt64Def(Bytes, 0);
  if Up then
    Whole := Whole + 1048575;
  Result := IntToStr(Whole div 1048576);
end;

{ The words for a refusal. }
function Why(const Answer: TAnswer): String;
var
  Reason, First, Second: String;
begin
  if HelperFailure <> '' then begin
    Result := FmtMessage(CustomMessage('Helper_Failed'), [HelperFailure]);
    Exit;
  end;
  Reason := Value(Answer, 'reason');
  First := Value(Answer, 'what');
  Second := Value(Answer, 'system');
  if Reason = 'no_space' then begin
    First := Megabytes(Value(Answer, 'needed'), True);
    Second := Megabytes(Value(Answer, 'free'), False);
  end;
  Result := FmtMessage(CustomMessage('Refused_' + Reason), [First, Second]);
end;

{ The size of the chosen parts: the numbers build.py counted. }
function SizeWords: String;
var
  Bytes: Int64;
begin
  Bytes := {#GameBytes};
  if WizardIsComponentSelected('server') then
    Bytes := Bytes + {#ServerBytes};
  if WizardIsComponentSelected('tools') then
    Bytes := Bytes + {#ToolsBytes};
  Result := ' --bytes ' + IntToStr(Bytes) + ' --largest {#LargestBytes}';
end;

function OnOff(const Part: String): String;
begin
  if WizardIsComponentSelected(Part) then
    Result := Part + '=on'
  else
    Result := Part + '=off';
end;

function IsPortable: Boolean;
begin
  Result := Portable;
end;

function StartsAgain: Boolean;
var
  I: Integer;
begin
  Result := False;
  for I := 1 to ParamCount do
    if CompareText(ParamStr(I), '/START') = 0 then
      Result := WizardSilent;
end;

{ Whether our links open with the launcher of Folder: the command the launcher registers (link_handler_windows.rs). }
function LinksAreOurs(const Folder: String): Boolean;
var
  Command: String;
begin
  Result := RegQueryStringValue(HKCU, 'Software\Classes\avalanche\shell\open\command', '', Command)
    and (CompareText(Command, '"' + AddBackslash(Folder) + 'Project Avalanche.exe" --link "%1"') = 0);
end;

function Given(const Name: String): Boolean;
begin
  Result := ExpandConstant('{param:' + Name + '|}') <> '';
end;

{ Our links are ticked unless the player has switched them off, for a new install and for one that is there: the launcher
  registers them at its start by the same rule. }
procedure ChooseLinks(const Answer: TAnswer);
begin
  LinksOff := Value(Answer, 'links') = 'off';
  if not Given('TASKS') and not Given('MERGETASKS') then
    if LinksOff then WizardSelectTasks('!links') else WizardSelectTasks('links');
end;

{ The parts and shortcuts an install has are chosen beforehand, so repairing it changes none of them. }
procedure ChooseAsInstalled(const Answer: TAnswer; const Folder: String);
var
  Parts: String;
begin
  if not Given('COMPONENTS') then begin
    Parts := 'game';
    if Value(Answer, 'server') = 'on' then Parts := Parts + ',server' else Parts := Parts + ',!server';
    if Value(Answer, 'tools') = 'on' then Parts := Parts + ',tools' else Parts := Parts + ',!tools';
    WizardSelectComponents(Parts);
  end;
  if not Given('TASKS') and not Given('MERGETASKS') then begin
    if FileExists(ExpandConstant('{userdesktop}\Project Avalanche.lnk')) then
      WizardSelectTasks('desktop')
    else
      WizardSelectTasks('!desktop');
  end;
end;

{ The question a strong warning asks, with another folder as the first answer. True: this one all the same. }
function TakesAnyway(const Folder, Warnings: String): Boolean;
var
  Answers: TArrayOfString;
begin
  Answers := [CustomMessage('Warned_Other'), CustomMessage('Warned_Anyway')];
  Result := TaskDialogMsgBox(CustomMessage('Warned_Heading'), Folder + #13#10#13#10 + Warnings, mbError, MB_YESNO,
    Answers, 0) = IDNO;
end;

function WarningTexts(const Ids: TArrayOfString): String;
var
  I: Integer;
begin
  Result := '';
  for I := 0 to GetArrayLength(Ids) - 1 do begin
    if Result <> '' then
      Result := Result + #13#10#13#10;
    Result := Result + CustomMessage('Warning_' + Ids[I]);
  end;
end;

{ The folder on the page judged. True: Accepted is the folder to use, and the page shows it. }
function JudgeFolder: Boolean;
var
  Answer: TAnswer;
  Folder, Other, Mild: String;
  Strong: TArrayOfString;
begin
  Result := False;
  Consent := False;
  Accepted := '';
  Answer := Ask('judge --folder ' + Quoted(WizardDirValue) + SizeWords);
  if Value(Answer, 'answer') <> 'ok' then begin
    if not WizardSilent then
      MsgBox(Why(Answer), mbError, MB_OK);
    Exit;
  end;
  Folder := Value(Answer, 'folder');
  Portable := Value(Answer, 'portable') = '1';
  if (Value(Answer, 'holds') = 'install') or (Value(Answer, 'holds') = 'flat') then begin
    if not WizardSilent and (MsgBox(CustomMessage('Folder_Repair'), mbInformation, MB_OKCANCEL) <> IDOK) then
      Exit;
    Consent := True;
    ChooseAsInstalled(Answer, Folder);
  end else if not WizardSilent then begin
    Strong := Values(Answer, 'strong');
    if GetArrayLength(Strong) > 0 then begin
      if not TakesAnyway(Folder, WarningTexts(Strong)) then
        Exit;
      Consent := True;
    end;
    Other := GetPreviousData('Folder', '');
    if (Other <> '') and (CompareText(Other, Folder) <> 0) and FileExists(AddBackslash(Other) + 'Project Avalanche.exe') then
      if MsgBox(FmtMessage(CustomMessage('Folder_Second'), [Other]), mbConfirmation, MB_OKCANCEL) <> IDOK then
        Exit;
    if Value(Answer, 'within') = '1' then
      if MsgBox(FmtMessage(CustomMessage('Folder_Within'), [Folder]), mbInformation, MB_OKCANCEL) <> IDOK then
        Exit;
    Mild := WarningTexts(Values(Answer, 'mild'));
    if Mild <> '' then
      if MsgBox(CustomMessage('Warned_Note') + #13#10#13#10 + Mild, mbInformation, MB_OKCANCEL) <> IDOK then
        Exit;
  end;
  ChooseLinks(Answer);
  WizardForm.DirEdit.Text := Folder;
  Accepted := Folder;
  Result := True;
end;

function InitializeSetup: Boolean;
begin
  Result := True;
  if IsAdmin and not WizardSilent then
    Result := MsgBox(CustomMessage('Admin'), mbConfirmation, MB_OKCANCEL or MB_DEFBUTTON2) = IDOK;
end;

{ An install Setup did not make is offered on a page of its own, before the folder page. }
procedure InitializeWizard;
var
  Answer: TAnswer;
  I: Integer;
begin
  SetArrayLength(FoundFolders, 0);
  if not WizardSilent and not Given('DIR') and (GetPreviousData('Folder', '') = '') then begin
    Answer := Ask('find');
    FoundFolders := Values(Answer, 'folder');
  end;
  if GetArrayLength(FoundFolders) > 0 then begin
    FoundPage := CreateInputOptionPage(wpWelcome, CustomMessage('Found_Title'), CustomMessage('Found_Description'),
      CustomMessage('Found_Text'), True, False);
    for I := 0 to GetArrayLength(FoundFolders) - 1 do
      FoundPage.Add(FmtMessage(CustomMessage('Found_Use'), [FoundFolders[I]]));
    FoundPage.Add(CustomMessage('Found_Other'));
    FoundPage.SelectedValueIndex := 0;
  end;
end;

function TakesFound: Boolean;
begin
  Result := (FoundPage <> nil) and (FoundPage.SelectedValueIndex < GetArrayLength(FoundFolders));
end;

function ShouldSkipPage(PageID: Integer): Boolean;
begin
  Result := (PageID = wpSelectDir) and TakesFound;
end;

function NextButtonClick(CurPageID: Integer): Boolean;
begin
  Result := True;
  if (FoundPage <> nil) and (CurPageID = FoundPage.ID) and TakesFound then begin
    WizardForm.DirEdit.Text := FoundFolders[FoundPage.SelectedValueIndex];
    Result := JudgeFolder;
  end else if CurPageID = wpSelectDir then
    { (silent: a refusal is told by PrepareToInstall, which ends Setup with its own exit code) }
    Result := JudgeFolder or WizardSilent;
end;

{ (without the setup type: there is one, and it has no name) }
function UpdateReadyMemo(Space, NewLine, MemoUserInfoInfo, MemoDirInfo, MemoTypeInfo, MemoComponentsInfo, MemoGroupInfo,
  MemoTasksInfo: String): String;
begin
  Result := MemoDirInfo + NewLine + NewLine + MemoComponentsInfo;
  if MemoTasksInfo <> '' then
    Result := Result + NewLine + NewLine + MemoTasksInfo;
end;

{ The last word before anything is changed: judged again, the programs that run, then the folder made ready. }
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Answer: TAnswer;
  Words, Reason: String;
begin
  Result := '';
  Words := 'prepare --folder ' + Quoted(WizardDirValue) + SizeWords + ' --parts ' + OnOff('server') + ',' + OnOff('tools');
  if Consent then
    Words := Words + ' --accept-warnings';
  if WizardSilent then
    Words := Words + ' --wait 60'
  else
    Words := Words + ' --wait 2';
  repeat
    Answer := Ask(Words);
    Reason := Value(Answer, 'reason');
    if (Value(Answer, 'answer') = 'ok') and (CompareText(Value(Answer, 'folder'), WizardDirValue) = 0) then begin
      NewInstall := Value(Answer, 'new') = '1';
      OldFiles := Value(Answer, 'flat') = '1';
      Portable := Value(Answer, 'portable') = '1';
      Exit;
    end;
    if (Reason <> 'running') and (Reason <> 'busy') then
      break;
  until SuppressibleMsgBox(Why(Answer), mbError, MB_RETRYCANCEL, IDCANCEL) <> IDRETRY;
  if Value(Answer, 'answer') = 'ok' then
    Result := 'avalanche-setup: ' + Value(Answer, 'folder')
  else
    Result := Why(Answer);
end;

{ The launcher came into app\ under another name (build.py: STAGED) and goes to its place in one step: Inno writes a file
  through a temporary one beside it, which a Setup that is killed would leave at the root, where nobody deletes it. }
procedure PlaceLauncher;
var
  Answer: TAnswer;
begin
  Answer := Ask('launcher --folder ' + Quoted(ExpandConstant('{app}')));
  if Value(Answer, 'answer') <> 'ok' then
    RaiseException(FmtMessage(CustomMessage('Launcher_Failed'), [Why(Answer)]));
end;

{ The launcher turns our links on or off itself, so the registry's entry has one author, and keeps what was ticked as the
  player's choice. It leaves another program's links alone. }
procedure SetLinks(const Wanted: Boolean);
var
  Code: Integer;
  Word: String;
begin
  if (Wanted = LinksAreOurs(ExpandConstant('{app}'))) and (Wanted <> LinksOff) then
    Exit;
  if Wanted then Word := 'on' else Word := 'off';
  if not Exec(ExpandConstant('{app}\Project Avalanche.exe'), '--link-handler ' + Word, ExpandConstant('{app}'), SW_HIDE,
    ewWaitUntilTerminated, Code) or (Code <> 0) then begin
    Log('--link-handler ' + Word + ': ' + IntToStr(Code));
    SuppressibleMsgBox(CustomMessage('Links_Failed'), mbInformation, MB_OK, IDOK);
  end;
end;

{ /LEAVE=<folder>: the launcher's "Move to another folder" started Setup; once the new install is whole, the old one's
  program files go (avalanche-setup leave: only an install of ours, by its names). }
procedure LeaveOld;
var
  Answer: TAnswer;
  Old: String;
begin
  Old := ExpandConstant('{param:LEAVE|}');
  if (Old = '') or (CompareText(RemoveBackslashUnlessRoot(Old), RemoveBackslashUnlessRoot(ExpandConstant('{app}'))) = 0) then
    Exit;
  Answer := Ask('leave --folder ' + Quoted(Old));
  if Value(Answer, 'answer') <> 'ok' then
    SuppressibleMsgBox(FmtMessage(CustomMessage('Leave_Failed'), [Old, Why(Answer)]), mbInformation, MB_OK, IDOK);
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  Answer: TAnswer;
begin
  if CurStep = ssPostInstall then begin
    Installed := True;
    if OldFiles then begin
      Answer := Ask('finish --folder ' + Quoted(ExpandConstant('{app}')));
      if Value(Answer, 'answer') <> 'ok' then
        SuppressibleMsgBox(FmtMessage(CustomMessage('Finish_Failed'), [Why(Answer)]), mbInformation, MB_OK, IDOK);
    end;
    SetLinks(WizardIsTaskSelected('links'));
    LeaveOld;
  end;
end;

procedure RegisterPreviousData(PreviousDataKey: Integer);
begin
  SetPreviousData(PreviousDataKey, 'Folder', ExpandConstant('{app}'));
end;

{ A new install that ended before its files were there leaves nothing. An older one keeps install.json: the next Setup
  knows the folder by it and puts it right. }
procedure DeinitializeSetup;
begin
  if NewInstall and not Installed then
    Ask('undo --folder ' + Quoted(WizardDirValue));
end;
