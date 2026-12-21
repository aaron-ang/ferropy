macro_rules! python_dlls {
    ($callback:ident $($tail:tt)*) => {
        $callback! {
            "python311", "python311_d", "python312", "python312_d", "python313", "python313_d",
            "python314", "python314_d", "python314t", "python314t_d", "python315", "python315_d",
            "python315t", "python315t_d";
            $($tail)*
        }
    };
}
