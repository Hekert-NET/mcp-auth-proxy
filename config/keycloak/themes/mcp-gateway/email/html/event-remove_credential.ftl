<#import "template.ftl" as layout>
<@layout.emailLayout title="A sign-in method was removed" preview="Was this you? Then you do not need to do anything.">
<@layout.hello/>
<@layout.p>A sign-in method was removed from your account. Was this you? Then you do not need to do anything.</@layout.p>
<@layout.when/>
<@layout.small>Was this not you? Choose a new password right away with &ldquo;Forgot password&rdquo; on the sign-in page.</@layout.small>
</@layout.emailLayout>
